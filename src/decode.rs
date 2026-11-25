//! Encoded bytes to GPU-ready images.

use std::io::{BufRead, Cursor, Seek};
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use gpui::RenderImage;
use image::metadata::Orientation;
use image::{DynamicImage, Frame, ImageDecoder, ImageReader, RgbaImage};

/// Taller images are split into tiles to stay under GPU texture size limits.
const TILE_HEIGHT: u32 = 4096;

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
}

/// Decodes `bytes`, downscaling to fit into `limit`
/// and turning clockwise by `turns` quarter turns.
pub fn decode(bytes: Vec<u8>, limit: Dims, turns: u8) -> Result<Decoded> {
    let file_size = bytes.len();
    let Pixels { data, dims, layout } = decode_image(bytes)?;
    ensure!(dims.width > 0 && dims.height > 0, "empty image");
    // Turning after downscaling moves fewer pixels.
    let target = turned(fit_within(turned(dims, turns), limit), turns);
    let data = if target == dims {
        data
    } else {
        resize(data, dims, target, layout)?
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
    Ok(Pixels { data, dims, layout })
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
    // The default 512 MiB cap counts JPEG XL's working buffers, failing on large images.
    reader.no_limits();
    reader.into_decoder().context("unknown format")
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
