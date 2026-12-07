use std::io::Cursor;
use std::sync::Once;

use image::codecs::png::PngEncoder;
use image::{
    ExtendedColorType, GrayImage, ImageEncoder, ImageFormat, Luma, Rgb, RgbImage, Rgba,
};
use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::{ColorPrimaries, ColorSpace, SingleColorPrimary};
use zune_core::options::EncoderOptions;
use zune_jpegxl::JxlSimpleEncoder;

use super::*;

const NO_LIMIT: Dims = Dims {
    width: u32::MAX,
    height: u32::MAX,
};

fn png(width: u32, height: u32) -> Vec<u8> {
    encode(RgbaImage::from_pixel(
        width,
        height,
        Rgba([10, 20, 30, 255]),
    ))
}

fn encode(image: impl Into<DynamicImage>) -> Vec<u8> {
    let mut bytes = Vec::new();
    image
        .into()
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .unwrap();
    bytes
}

fn first_pixel(decoded: &Decoded) -> [u8; 4] {
    decoded.tiles[0].as_bytes(0).unwrap()[..4]
        .try_into()
        .unwrap()
}

fn tile_size(decoded: &Decoded, index: usize) -> (i32, i32) {
    let size = decoded.tiles[index].size(0);
    (size.width.0, size.height.0)
}

fn register_jxl() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        jxl_image_rs_integration::register_image_decoding_hook();
    });
}

#[test]
fn decodes_png_as_bgra() {
    let bytes = png(3, 2);
    let file_size = bytes.len();
    let decoded = decode(bytes, NO_LIMIT, 0).unwrap();
    assert_eq!(
        decoded.dims,
        Dims {
            width: 3,
            height: 2
        }
    );
    assert_eq!(decoded.file_size, file_size);
    assert_eq!(decoded.tiles.len(), 1);
    assert_eq!(
        &decoded.tiles[0].as_bytes(0).unwrap()[..4],
        [30, 20, 10, 255]
    );
}

#[test]
fn every_layout_becomes_bgra_at_the_limit() {
    let limit = Dims {
        width: 200,
        height: 200,
    };
    for (bytes, bgra) in [
        (
            encode(GrayImage::from_pixel(400, 100, Luma([40]))),
            [40, 40, 40, 255],
        ),
        (
            encode(RgbImage::from_pixel(400, 100, Rgb([10, 20, 30]))),
            [30, 20, 10, 255],
        ),
        (
            encode(RgbaImage::from_pixel(400, 100, Rgba([10, 20, 30, 128]))),
            [30, 20, 10, 128],
        ),
    ] {
        for (limit, size) in [(NO_LIMIT, (400, 100)), (limit, (200, 50))] {
            let decoded = decode(bytes.clone(), limit, 0).unwrap();
            assert_eq!(first_pixel(&decoded), bgra);
            assert_eq!(tile_size(&decoded, 0), size);
        }
    }
}

/// PNG of a 2x2 image filled with `pixel`, tagged with `icc`.
fn tagged_png(pixel: [u8; 3], icc: Option<Vec<u8>>) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = PngEncoder::new(&mut bytes);
    if let Some(icc) = icc {
        encoder.set_icc_profile(icc).unwrap();
    }
    let image = RgbImage::from_pixel(2, 2, Rgb(pixel));
    encoder
        .write_image(image.as_raw(), 2, 2, ExtendedColorType::Rgb8)
        .unwrap();
    bytes
}

const P3_ORANGE: [u8; 3] = [200, 100, 50];
/// `P3_ORANGE` in sRGB, from the P3 and sRGB primaries and the sRGB curve.
const P3_ORANGE_IN_SRGB: [u8; 3] = [215, 93, 31];

#[track_caller]
fn assert_near(decoded: &Decoded, rgb: [u8; 3]) {
    let [b, g, r, a] = first_pixel(decoded);
    let near = (0..3).all(|i| [r, g, b][i].abs_diff(rgb[i]) <= 2);
    assert!(near && a == 255, "{:?}", [r, g, b, a]);
}

#[test]
fn display_p3_pixels_become_srgb_while_untagged_stay() {
    let p3 = ColorProfile::new_display_p3().encode().unwrap();

    let untagged = decode(tagged_png(P3_ORANGE, None), NO_LIMIT, 0).unwrap();
    let tagged = decode(tagged_png(P3_ORANGE, Some(p3.clone())), NO_LIMIT, 0).unwrap();

    assert_eq!(first_pixel(&untagged), [50, 100, 200, 255]);
    assert_near(&tagged, P3_ORANGE_IN_SRGB);
    assert!(srgb_transform(&p3, Layout::Rgba).is_some());
}

#[test]
fn srgb_tagged_pixels_stay_as_decoded() {
    let srgb = ColorProfile::new_srgb().encode().unwrap();

    let untagged = decode(tagged_png(P3_ORANGE, None), NO_LIMIT, 0).unwrap();
    let tagged = decode(tagged_png(P3_ORANGE, Some(srgb.clone())), NO_LIMIT, 0).unwrap();

    assert_eq!(tagged.tiles[0].as_bytes(0), untagged.tiles[0].as_bytes(0));
    assert!(srgb_transform(&srgb, Layout::Rgb).is_none());
    assert!(srgb_transform(&srgb, Layout::Rgba).is_none());
}

/// Lossless JPEG XL of a 3x2 image filled with `pixel`.
fn jxl(colorspace: ColorSpace, pixel: &[u8]) -> Vec<u8> {
    let data = pixel.repeat(6);
    let options = EncoderOptions::new(3, 2, colorspace, BitDepth::Eight);
    let mut bytes = Vec::new();
    JxlSimpleEncoder::new(&data, options)
        .encode(&mut bytes)
        .unwrap();
    bytes
}

/// Lossless JPEG XL of a 3x2 RGB image filled with `pixel`, in Display P3.
fn p3_jxl(pixel: [u8; 3]) -> Vec<u8> {
    let point = |x, y| SingleColorPrimary { x, y, z: 0. };
    let p3 = ColorPrimaries {
        red: point(0.680, 0.320),
        green: point(0.265, 0.690),
        blue: point(0.150, 0.060),
        white_point: point(0.3127, 0.3290),
    };
    let data = pixel.repeat(6);
    let options = EncoderOptions::new(3, 2, ColorSpace::RGB, BitDepth::Eight);
    let mut bytes = Vec::new();
    JxlSimpleEncoder::new(&data, options)
        .set_color_primaries(p3)
        .encode(&mut bytes)
        .unwrap();
    bytes
}

#[test]
fn display_p3_jxl_becomes_srgb_while_srgb_jxl_stays() {
    let srgb = decode(jxl(ColorSpace::RGB, &P3_ORANGE), NO_LIMIT, 0).unwrap();
    let p3 = decode(p3_jxl(P3_ORANGE), NO_LIMIT, 0).unwrap();

    assert_eq!(first_pixel(&srgb), [50, 100, 200, 255]);
    assert_near(&p3, P3_ORANGE_IN_SRGB);
}

fn pixel(decoded: &Decoded, x: usize, y: usize) -> [u8; 4] {
    let width = usize::try_from(tile_size(decoded, 0).0).unwrap();
    let start = (y * width + x) * 4;
    decoded.tiles[0].as_bytes(0).unwrap()[start..start + 4]
        .try_into()
        .unwrap()
}

#[test]
fn jxl_layouts_become_bgra() {
    for (colorspace, source, bgra) in [
        (ColorSpace::Luma, &[40][..], [40, 40, 40, 255]),
        (ColorSpace::LumaA, &[40, 128], [40, 40, 40, 128]),
        (ColorSpace::RGB, &[10, 20, 30], [30, 20, 10, 255]),
        (ColorSpace::RGBA, &[10, 20, 30, 128], [30, 20, 10, 128]),
    ] {
        let decoded = decode(jxl(colorspace, source), NO_LIMIT, 0).unwrap();
        assert_eq!(tile_size(&decoded, 0), (3, 2), "{colorspace:?}");
        assert_eq!(first_pixel(&decoded), bgra, "{colorspace:?}");
    }
}

#[test]
fn rotated_lossy_jxl_is_upright() {
    let bytes = include_bytes!("../tests/fixtures/rotated.jxl");
    let decoded = decode(bytes.to_vec(), NO_LIMIT, 0).unwrap();
    assert_eq!(
        decoded.dims,
        Dims {
            width: 8,
            height: 16
        }
    );
    let [b, _, r, _] = pixel(&decoded, 0, 0);
    assert!(
        r > 200 && b < 60,
        "red expected at the top left, got r {r} b {b}"
    );
    let [b, _, r, _] = pixel(&decoded, 7, 0);
    assert!(
        b > 200 && r < 60,
        "blue expected at the top right, got r {r} b {b}"
    );
}

#[test]
fn downscales_to_limit_keeping_source_dims() {
    let decoded = decode(
        png(400, 100),
        Dims {
            width: 200,
            height: 200,
        },
        0,
    )
    .unwrap();
    assert_eq!(
        decoded.dims,
        Dims {
            width: 400,
            height: 100
        }
    );
    assert_eq!(tile_size(&decoded, 0), (200, 50));
}

#[test]
fn turns_clockwise_by_quarter_turns() {
    let mut image = RgbImage::new(3, 2);
    image.put_pixel(0, 0, Rgb([255, 0, 0]));
    let bytes = encode(image);
    for (turns, size, red) in [
        (1, (2, 3), (1, 0)),
        (2, (3, 2), (2, 1)),
        (3, (2, 3), (0, 2)),
    ] {
        let decoded = decode(bytes.clone(), NO_LIMIT, turns).unwrap();
        assert_eq!(tile_size(&decoded, 0), size, "{turns}");
        assert_eq!(pixel(&decoded, red.0, red.1), [0, 0, 255, 255], "{turns}");
    }
}

#[test]
fn turns_after_fitting_the_turned_image_into_the_limit() {
    let limit = Dims {
        width: 200,
        height: 200,
    };
    let decoded = decode(png(400, 100), limit, 1).unwrap();
    assert_eq!(
        decoded.dims,
        Dims {
            width: 100,
            height: 400
        }
    );
    assert_eq!(tile_size(&decoded, 0), (50, 200));
}

#[test]
fn splits_tall_images_into_tiles() {
    let decoded = decode(png(2, TILE_HEIGHT + 10), NO_LIMIT, 0).unwrap();
    assert_eq!(decoded.tiles.len(), 2);
    assert_eq!(
        tile_size(&decoded, 0),
        (2, i32::try_from(TILE_HEIGHT).unwrap())
    );
    assert_eq!(tile_size(&decoded, 1), (2, 10));
}

#[test]
fn rejects_unknown_format() {
    let err = decode(b"not an image".to_vec(), NO_LIMIT, 0).unwrap_err();
    assert_eq!(err.to_string(), "unknown format");
}

#[test]
fn dimensions_read_header() {
    register_jxl();
    let jxl = include_bytes!("../tests/fixtures/rotated.jxl");
    assert_eq!(
        dimensions(Cursor::new(jxl.to_vec())).unwrap(),
        Dims {
            width: 8,
            height: 16
        }
    );
    assert_eq!(
        dimensions(Cursor::new(png(5, 7))).unwrap(),
        Dims {
            width: 5,
            height: 7
        }
    );
}

#[test]
fn fit_within_keeps_aspect_and_never_upscales() {
    let limit = Dims {
        width: 100,
        height: 100,
    };
    assert_eq!(
        fit_within(
            Dims {
                width: 50,
                height: 20
            },
            limit
        ),
        Dims {
            width: 50,
            height: 20
        }
    );
    assert_eq!(
        fit_within(
            Dims {
                width: 400,
                height: 200
            },
            limit
        ),
        Dims {
            width: 100,
            height: 50
        }
    );
    assert_eq!(
        fit_within(
            Dims {
                width: 10,
                height: 5000
            },
            limit
        ),
        Dims {
            width: 1,
            height: 100
        }
    );
}

/// PNG whose header claims 100k x 100k RGBA, with no pixel data.
fn png_bomb() -> Vec<u8> {
    let mut header = b"IHDR".to_vec();
    header.extend(100_000_u32.to_be_bytes());
    header.extend(100_000_u32.to_be_bytes());
    header.extend([8, 6, 0, 0, 0]);
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    for chunk in [header, b"IDAT".to_vec(), b"IEND".to_vec()] {
        bytes.extend(u32::try_from(chunk.len() - 4).unwrap().to_be_bytes());
        bytes.extend(&chunk);
        bytes.extend(crc32(&chunk).to_be_bytes());
    }
    bytes
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[test]
fn refuses_images_claiming_huge_sizes() {
    let err = decode(png_bomb(), NO_LIMIT, 0).unwrap_err();
    assert!(err.to_string().starts_with("too large"), "{err:#}");
    let err = dimensions(Cursor::new(png_bomb())).unwrap_err();
    assert!(err.to_string().starts_with("too large"), "{err:#}");
}
