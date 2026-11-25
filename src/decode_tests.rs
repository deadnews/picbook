use std::io::Cursor;
use std::sync::Once;

use image::{GrayImage, ImageFormat, Luma, Rgb, RgbImage, Rgba};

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

fn pixel(decoded: &Decoded, x: usize, y: usize) -> [u8; 4] {
    let width = usize::try_from(tile_size(decoded, 0).0).unwrap();
    let start = (y * width + x) * 4;
    decoded.tiles[0].as_bytes(0).unwrap()[start..start + 4]
        .try_into()
        .unwrap()
}

fn register_jxl() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        jxl_oxide::integration::register_image_decoding_hook();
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

#[test]
fn decodes_jxl() {
    register_jxl();
    let bytes = include_bytes!("../tests/fixtures/image.jxl");
    let decoded = decode(bytes.to_vec(), NO_LIMIT, 0).unwrap();
    assert_eq!(
        decoded.dims,
        Dims {
            width: 320,
            height: 240
        }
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
    let jxl = include_bytes!("../tests/fixtures/image.jxl");
    assert_eq!(
        dimensions(Cursor::new(jxl.to_vec())).unwrap(),
        Dims {
            width: 320,
            height: 240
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
