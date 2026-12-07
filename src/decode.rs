//! Encoded bytes to GPU-ready images.

use std::io::{BufRead, Cursor, Seek};
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use gpui::RenderImage;
use image::metadata::Orientation;
use image::{DynamicImage, Frame, ImageDecoder, ImageReader, Limits, RgbaImage};
use jxl::api::{
    Event, ExtraChannel, JxlColorProfile, JxlColorType, JxlDataFormat, JxlDecoder,
    JxlDecoderOptions, JxlOutputBuffer, JxlParallelRunner, JxlParallelRunnerFun,
    JxlPixelFormat,
};
use moxcms::{ColorProfile, DataColorSpace, Transform8BitExecutor, TransformOptions};
use rayon::prelude::*;

/// Taller images are split into tiles to stay under GPU texture size limits.
const TILE_HEIGHT: u32 = 4096;
/// Headers can claim any size: bigger images are refused before decoding.
const MAX_DECODED_BYTES: u64 = 2 << 30;

/// Size in device pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dims {
    pub width: u32,
    pub height: u32,
}

/// Channels of the decoded pixels, kept through resizing: an unused alpha costs time.
#[derive(Clone, Copy)]
enum Layout {
    Gray,
    Rgb,
    Rgba,
}

impl Layout {
    fn pixel_type(self) -> PixelType {
        match self {
            Self::Gray => PixelType::U8,
            Self::Rgb => PixelType::U8x3,
            Self::Rgba => PixelType::U8x4,
        }
    }
}

#[derive(Debug)]
pub struct Decoded {
    /// Top to bottom, in BGRA.
    pub tiles: Vec<Arc<RenderImage>>,
    /// Source size, before downscaling, turned like the tiles.
    pub dims: Dims,
    pub file_size: usize,
}

/// Decoded pixels, upright, before downscaling.
struct Pixels {
    data: Vec<u8>,
    dims: Dims,
    layout: Layout,
    /// `None` leaves the pixels as decoded.
    to_srgb: Option<Arc<Transform8BitExecutor>>,
}

/// Decodes `bytes`, downscaling to fit into `limit`
/// and turning clockwise by `turns` quarter turns.
pub fn decode(bytes: Vec<u8>, limit: Dims, turns: u8) -> Result<Decoded> {
    let file_size = bytes.len();
    let Pixels {
        data,
        dims,
        layout,
        to_srgb,
    } = if is_jxl(&bytes) {
        decode_jxl(&bytes)?
    } else {
        decode_image(bytes)?
    };
    ensure!(dims.width > 0 && dims.height > 0, "empty image");
    // Turning after downscaling moves fewer pixels.
    let target = turned(fit_within(turned(dims, turns), limit), turns);
    let data = if target == dims {
        data
    } else {
        resize(data, dims, target, layout)?
    };
    // Converting after downscaling touches fewer pixels.
    let data = match to_srgb {
        Some(transform) => convert(transform.as_ref(), &data)?,
        None => data,
    };
    let data = turn(data, target, turns, layout);
    let target = turned(target, turns);
    Ok(Decoded {
        tiles: into_tiles(&data, target.width, layout),
        dims: turned(dims, turns),
        file_size,
    })
}

fn turned(dims: Dims, turns: u8) -> Dims {
    if turns.is_multiple_of(2) {
        dims
    } else {
        Dims {
            width: dims.height,
            height: dims.width,
        }
    }
}

/// Pixels of a `dims` image, turned clockwise by `turns` quarter turns.
fn turn(pixels: Vec<u8>, dims: Dims, turns: u8, layout: Layout) -> Vec<u8> {
    if turns.is_multiple_of(4) {
        return pixels;
    }
    let size = layout.pixel_type().size();
    let (width, height) = (dims.width as usize, dims.height as usize);
    let mut turned = vec![0; pixels.len()];
    for (i, pixel) in pixels.chunks_exact(size).enumerate() {
        let (x, y) = (i % width, i / width);
        let to = match turns % 4 {
            1 => x * height + height - 1 - y,
            2 => (height - 1 - y) * width + width - 1 - x,
            _ => (width - 1 - x) * height + y,
        };
        turned[to * size..(to + 1) * size].copy_from_slice(pixel);
    }
    turned
}

fn decode_image(bytes: Vec<u8>) -> Result<Pixels> {
    let mut decoder = open(Cursor::new(bytes))?;
    let orientation = decoder.orientation().context("read orientation")?;
    // A broken profile shouldn't hide the image.
    let icc = decoder.icc_profile().ok().flatten();
    let mut image = DynamicImage::from_decoder(decoder).context("decode")?;
    image.apply_orientation(orientation);
    let dims = Dims {
        width: image.width(),
        height: image.height(),
    };
    let color = image.color();
    let (data, layout) = if color.has_alpha() {
        (image.into_rgba8().into_raw(), Layout::Rgba)
    } else if color.has_color() {
        (image.into_rgb8().into_raw(), Layout::Rgb)
    } else {
        (image.into_luma8().into_raw(), Layout::Gray)
    };
    let to_srgb = icc.and_then(|icc| srgb_transform(&icc, layout));
    Ok(Pixels {
        data,
        dims,
        layout,
        to_srgb,
    })
}

/// `None` for gray pixels, sRGB profiles, and profiles that aren't usable RGB ones.
fn srgb_transform(icc: &[u8], layout: Layout) -> Option<Arc<Transform8BitExecutor>> {
    let layout = match layout {
        Layout::Gray => return None,
        Layout::Rgb => moxcms::Layout::Rgb,
        Layout::Rgba => moxcms::Layout::Rgba,
    };
    let profile = ColorProfile::new_from_slice(icc).ok()?;
    if profile.color_space != DataColorSpace::Rgb {
        return None;
    }
    let srgb = ColorProfile::new_srgb();
    profile
        .create_transform_8bit(layout, &srgb, layout, TransformOptions::default())
        .ok()
        .filter(|transform| !is_near_identity(transform.as_ref()))
}

/// Whether `transform` moves no channel of a sample by more than one level, as sRGB does.
fn is_near_identity(transform: &Transform8BitExecutor) -> bool {
    // Varied colors in whole pixels of either 3 or 4 channels.
    let sample: Vec<u8> = (0..252u8).map(|i| i.wrapping_mul(97)).collect();
    let mut converted = vec![0; sample.len()];
    transform.transform(&sample, &mut converted).is_ok()
        && sample
            .iter()
            .zip(&converted)
            .all(|(a, b)| a.abs_diff(*b) <= 1)
}

fn convert(transform: &Transform8BitExecutor, pixels: &[u8]) -> Result<Vec<u8>> {
    let mut converted = vec![0; pixels.len()];
    transform
        .transform(pixels, &mut converted)
        .context("convert to srgb")?;
    Ok(converted)
}

fn is_jxl(bytes: &[u8]) -> bool {
    const CODESTREAM: &[u8] = &[0xff, 0x0a];
    const CONTAINER: &[u8] = &[
        0, 0, 0, 0x0c, b'J', b'X', b'L', b' ', 0x0d, 0x0a, 0x87, 0x0a,
    ];
    bytes.starts_with(CODESTREAM) || bytes.starts_with(CONTAINER)
}

/// The `image` integration of jxl-rs decodes on one thread, several times slower.
fn decode_jxl(mut bytes: &[u8]) -> Result<Pixels> {
    let mut decoder = JxlDecoder::new(JxlDecoderOptions::default());
    let event = decoder
        .process(&mut bytes, None, Some(&mut Rayon))
        .context("read header")?;
    ensure!(event == Event::BasicInfo, "truncated header");
    let info = decoder.basic_info().expect("follows the basic info event");
    let (width, height) = info.size;
    let channels = info.extra_channels.len();
    let alpha = info
        .extra_channels
        .iter()
        .any(|channel| channel.ec_type == ExtraChannel::Alpha);
    let gray = decoder
        .current_pixel_format()
        .expect("follows the basic info event")
        .color_type
        .is_grayscale();
    let (color_type, layout) = match (gray, alpha) {
        (_, true) => (JxlColorType::Rgba, Layout::Rgba),
        (false, false) => (JxlColorType::Rgb, Layout::Rgb),
        (true, false) => (JxlColorType::Grayscale, Layout::Gray),
    };
    decoder
        .set_pixel_format(JxlPixelFormat {
            color_type,
            color_data_format: Some(JxlDataFormat::U8 { bit_depth: 8 }),
            extra_channel_format: vec![None; channels],
        })
        .context("set pixel format")?;
    // Read after the pixel format, which can change the output profile.
    let to_srgb = decoder
        .output_color_profile()
        .and_then(JxlColorProfile::try_as_icc)
        .and_then(|icc| srgb_transform(&icc, layout));

    let row_bytes = width.saturating_mul(layout.pixel_type().size());
    ensure_size(u64::try_from(row_bytes.saturating_mul(height)).unwrap_or(u64::MAX))?;
    let mut data = vec![0; row_bytes * height];
    let mut output = JxlOutputBuffer::new(&mut data, height, row_bytes);
    loop {
        let event = decoder
            .process(
                &mut bytes,
                Some(std::slice::from_mut(&mut output)),
                Some(&mut Rayon),
            )
            .context("decode")?;
        match event {
            Event::FrameHeader => {}
            Event::FrameComplete { .. } => break,
            _ => bail!("truncated image"),
        }
    }
    let dims = Dims {
        width: u32::try_from(width).context("image too wide")?,
        height: u32::try_from(height).context("image too tall")?,
    };
    Ok(Pixels {
        data,
        dims,
        layout,
        to_srgb,
    })
}

/// Runs jxl-rs work on the global rayon pool.
struct Rayon;

impl JxlParallelRunner for Rayon {
    fn run(&mut self, num: usize, fun: &JxlParallelRunnerFun<'_>) -> jxl::error::Result<()> {
        (0..num).into_par_iter().try_for_each(fun)
    }

    fn num_threads(&self) -> usize {
        rayon::current_num_threads()
    }
}

/// Size from the image header, accounting for EXIF rotation.
pub fn dimensions(reader: impl BufRead + Seek + 'static) -> Result<Dims> {
    let mut decoder = open(reader)?;
    let (width, height) = decoder.dimensions();
    let rotated = matches!(
        decoder.orientation().context("read orientation")?,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    Ok(if rotated {
        Dims {
            width: height,
            height: width,
        }
    } else {
        Dims { width, height }
    })
}

fn open(reader: impl BufRead + Seek + 'static) -> Result<impl ImageDecoder> {
    let mut reader = ImageReader::new(reader)
        .with_guessed_format()
        .context("detect format")?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);
    let decoder = reader.into_decoder().context("unknown format")?;
    ensure_size(decoder.total_bytes())?;
    Ok(decoder)
}

fn ensure_size(decoded_bytes: u64) -> Result<()> {
    ensure!(
        decoded_bytes <= MAX_DECODED_BYTES,
        "too large: {} MiB decoded",
        decoded_bytes >> 20
    );
    Ok(())
}

/// Largest size with the aspect ratio of `dims` that fits into `limit`, never upscaled.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the result is at most `dims`"
)]
fn fit_within(dims: Dims, limit: Dims) -> Dims {
    if dims.width <= limit.width && dims.height <= limit.height {
        return dims;
    }
    let scale = (f64::from(limit.width) / f64::from(dims.width))
        .min(f64::from(limit.height) / f64::from(dims.height));
    let scaled = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
    Dims {
        width: scaled(dims.width),
        height: scaled(dims.height),
    }
}

fn resize(pixels: Vec<u8>, dims: Dims, target: Dims, layout: Layout) -> Result<Vec<u8>> {
    let pixel_type = layout.pixel_type();
    let src = Image::from_vec_u8(dims.width, dims.height, pixels, pixel_type)
        .context("wrap pixels")?;
    let mut dst = Image::new(target.width, target.height, pixel_type);
    let options =
        ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::CatmullRom));
    Resizer::new()
        .resize(&src, &mut dst, &options)
        .context("resize")?;
    Ok(dst.into_vec())
}

fn into_tiles(pixels: &[u8], width: u32, layout: Layout) -> Vec<Arc<RenderImage>> {
    let row_bytes = width as usize * layout.pixel_type().size();
    pixels
        .chunks(row_bytes * TILE_HEIGHT as usize)
        .map(|chunk| {
            let rows = u32::try_from(chunk.len() / row_bytes).expect("rows fit in u32 height");
            let bgra = match layout {
                Layout::Gray => to_bgra::<1>(chunk, |&[v]| [v, v, v, 255]),
                Layout::Rgb => to_bgra::<3>(chunk, |&[r, g, b]| [b, g, r, 255]),
                Layout::Rgba => to_bgra::<4>(chunk, |&[r, g, b, a]| [b, g, r, a]),
            };
            let tile = RgbaImage::from_raw(width, rows, bgra).expect("chunk holds whole rows");
            Arc::new(RenderImage::new(vec![Frame::new(tile)]))
        })
        .collect()
}

fn to_bgra<const N: usize>(pixels: &[u8], convert: impl Fn(&[u8; N]) -> [u8; 4]) -> Vec<u8> {
    let pixels = pixels.as_chunks::<N>().0;
    let mut bgra = vec![0; pixels.len() * 4];
    for (out, pixel) in bgra.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
        *out = convert(pixel);
    }
    bgra
}

#[cfg(test)]
#[path = "decode_tests.rs"]
mod tests;
