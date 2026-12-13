use std::collections::HashMap;
use std::fs;
use std::io::Write;

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::*;

fn env_map(book: &Book, index: usize, last_visible: usize) -> HashMap<&'static str, OsString> {
    env(book, index, last_visible).into_iter().collect()
}

#[test]
fn archive_pages_name_the_archive_and_the_stored_entry() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("book.cbz");
    let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
    for name in ["./p/1.png", "./p/2.png"] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(b"page").unwrap();
    }
    zip.finish().unwrap();
    let book = Book::open(&path).unwrap().book;

    let env = env_map(&book, 0, 1);

    assert_eq!(
        env["PICBOOK_ARCHIVE"],
        dunce::canonicalize(&path).unwrap().as_os_str()
    );
    assert_eq!(env["PICBOOK_ARCHIVE_NAME"], "book");
    assert_eq!(env["PICBOOK_ARCHIVE_ENTRY"], "./p/1.png");
    assert_eq!(env["PICBOOK_PAGE_NAME"], "1.png");
    assert_eq!(env["PICBOOK_PAGE"], "1");
    assert_eq!(env["PICBOOK_LAST_VISIBLE_PAGE"], "2");
    assert_eq!(env["PICBOOK_PAGE_COUNT"], "2");
    assert!(!env.contains_key("PICBOOK_IMAGE"));
}

#[test]
fn folder_pages_name_the_image() {
    let root = tempfile::tempdir().unwrap();
    for name in ["1.png", "2.png", "3.png"] {
        fs::write(root.path().join(name), b"").unwrap();
    }
    let book = Book::open(root.path()).unwrap().book;

    let env = env_map(&book, 1, 1);

    assert_eq!(env["PICBOOK_IMAGE"], book.pages[1].file().as_os_str());
    assert_eq!(env["PICBOOK_PAGE_NAME"], "2.png");
    assert_eq!(env["PICBOOK_PAGE"], "2");
    assert_eq!(env["PICBOOK_PAGE_COUNT"], "3");
    for name in [
        "PICBOOK_ARCHIVE",
        "PICBOOK_ARCHIVE_NAME",
        "PICBOOK_ARCHIVE_ENTRY",
    ] {
        assert!(!env.contains_key(name), "{name}");
    }
}

#[test]
fn stamp_tells_a_rewritten_file_from_an_untouched_or_missing_one() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("book.cbz");
    fs::write(&path, b"one").unwrap();
    let before = stamp(&path);

    assert_eq!(stamp(&path), before);
    fs::write(&path, b"longer").unwrap();
    assert_ne!(stamp(&path), before);
    fs::remove_file(&path).unwrap();
    assert_eq!(stamp(&path), None);
}
