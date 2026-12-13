use std::fs;
use std::io::{Cursor, Write};
use std::path::MAIN_SEPARATOR;

use image::{ImageFormat, Rgb, RgbImage};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::*;

fn page_names(book: &Book) -> Vec<String> {
    (0..book.pages.len())
        .map(|i| book.page_name(i).replace(MAIN_SEPARATOR, "/"))
        .collect()
}

fn encode(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
    let mut bytes = Vec::new();
    RgbImage::from_pixel(width, height, Rgb([10, 20, 30]))
        .write_to(&mut Cursor::new(&mut bytes), format)
        .unwrap();
    bytes
}

fn touch(root: &Path, names: &[&str]) {
    for name in names {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"").unwrap();
    }
}

#[test]
fn open_image_lists_its_folder_recursively_and_starts_at_it() {
    let root = tempfile::tempdir().unwrap();
    touch(root.path(), &["1.png", "2.png", "sub/3.png"]);
    let opened = Book::open(&root.path().join("2.png")).unwrap();
    assert_eq!(page_names(&opened.book), ["1.png", "2.png", "sub/3.png"]);
    assert_eq!(opened.start, Some(1));
    assert!(!opened.book.is_archive);
}

#[test]
fn open_hidden_image_still_shows_it() {
    let root = tempfile::tempdir().unwrap();
    touch(root.path(), &["1.png", ".2.png"]);
    let opened = Book::open(&root.path().join(".2.png")).unwrap();
    assert_eq!(page_names(&opened.book), [".2.png", "1.png"]);
    assert_eq!(opened.start, Some(0));
}

#[test]
fn open_folder_has_no_start() {
    let root = tempfile::tempdir().unwrap();
    touch(root.path(), &["sub/1.png"]);
    let opened = Book::open(root.path()).unwrap();
    assert_eq!(page_names(&opened.book), ["sub/1.png"]);
    assert_eq!(opened.start, None);
}

#[test]
fn open_folder_without_images_fails() {
    let root = tempfile::tempdir().unwrap();
    let err = Book::open(root.path()).unwrap_err();
    assert!(err.to_string().starts_with("no images in"), "{err}");
}

#[test]
fn open_unsupported_file_fails() {
    let root = tempfile::tempdir().unwrap();
    touch(root.path(), &["notes.txt"]);
    let err = Book::open(&root.path().join("notes.txt")).unwrap_err();
    assert!(err.to_string().starts_with("unsupported file"), "{err}");
}

#[test]
fn archive_pages_are_sorted_and_readable() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("book.cbz");
    let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
    for (name, data) in [
        ("p/10.png", b"ten"),
        ("p/2.png", b"two"),
        ("info.txt", b"txt"),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();

    let opened = Book::open(&path).unwrap();
    assert_eq!(
        page_names(&opened.book),
        ["book.cbz/p/2.png", "book.cbz/p/10.png"]
    );
    assert_eq!(opened.start, None);
    assert!(opened.book.is_archive);
    assert_eq!(opened.book.pages[1].read().unwrap(), b"ten");
}

#[test]
fn archive_entry_with_false_size_reads() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/false-size.cbz");
    let opened = Book::open(&path).unwrap();
    assert_eq!(opened.book.pages[0].read().unwrap(), [b'x'; 100]);
}

#[test]
fn dimensions_read_past_large_metadata() {
    let jpeg = encode(100, 60, ImageFormat::Jpeg);
    let mut bytes = jpeg[..2].to_vec();
    for _ in 0..5 {
        bytes.extend_from_slice(&[0xFF, 0xFE, 0xFF, 0xFF]);
        bytes.resize(bytes.len() + 0xFFFD, 0);
    }
    bytes.extend_from_slice(&jpeg[2..]);
    let header = usize::try_from(HEADER_BYTES).unwrap();
    assert!(dimensions(Cursor::new(bytes[..header].to_vec())).is_err());

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("1.jpg");
    fs::write(&path, bytes).unwrap();
    assert_eq!(
        Page::File(path).dimensions().unwrap(),
        Dims {
            width: 100,
            height: 60
        }
    );
}

#[test]
fn archive_page_dimensions() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("book.cbz");
    let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
    zip.start_file("1.png", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(&encode(30, 20, ImageFormat::Png)).unwrap();
    zip.finish().unwrap();

    let opened = Book::open(&path).unwrap();
    assert_eq!(
        opened.book.pages[0].dimensions().unwrap(),
        Dims {
            width: 30,
            height: 20
        }
    );
}
