use std::fs::{self, File};
use std::io::{Cursor, Write};

use gpui::{Pixels, Size, TestAppContext};
use image::{ImageFormat, RgbImage};
use tempfile::TempDir;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::*;

const IMAGES: WindowSize = WindowSize {
    maximized: false,
    width: 800.,
    height: 600.,
};
const ARCHIVES: WindowSize = WindowSize {
    maximized: false,
    width: 600.,
    height: 900.,
};

fn sized_state(dir: &TempDir) -> Files {
    let files = Files {
        positions: dir.path().join("positions.tsv"),
        settings: dir.path().join("settings.tsv"),
    };
    state::save(&files.settings, state::window_key(false), &IMAGES).unwrap();
    state::save(&files.settings, state::window_key(true), &ARCHIVES).unwrap();
    files
}

fn png() -> Vec<u8> {
    let mut bytes = Vec::new();
    RgbImage::new(1, 1)
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .unwrap();
    bytes
}

fn image(dir: &TempDir) -> PathBuf {
    let images = dir.path().join("images");
    fs::create_dir(&images).unwrap();
    let path = images.join("1.png");
    fs::write(&path, png()).unwrap();
    path
}

fn archive(dir: &TempDir) -> PathBuf {
    let path = dir.path().join("book.cbz");
    let mut zip = ZipWriter::new(File::create(&path).unwrap());
    zip.start_file("1.png", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(&png()).unwrap();
    zip.finish().unwrap();
    path
}

fn url(path: &Path) -> String {
    Url::from_file_path(path).unwrap().into()
}

fn size_of(saved: WindowSize) -> Size<Pixels> {
    size(px(saved.width), px(saved.height))
}

fn window_sizes(cx: &TestAppContext) -> Vec<Size<Pixels>> {
    cx.update(|cx| {
        cx.windows()
            .into_iter()
            .map(|window| {
                window
                    .update(cx, |_, window, _| window.bounds().size)
                    .unwrap()
            })
            .collect()
    })
}

#[test]
fn file_urls_decode_to_paths() {
    let path = std::env::temp_dir().join("my comics").join("ф.cbz");
    let url = Url::from_file_path(&path).unwrap();
    assert!(url.as_str().ends_with("/my%20comics/%D1%84.cbz"), "{url}");
    assert_eq!(file_path(url.as_str()), Some(path));
}

#[test]
fn other_urls_have_no_path() {
    for url in [
        "https://example.com/a.png",
        "mailto:a@example.com",
        "picbook:///a.png",
        "a.png",
    ] {
        assert_eq!(file_path(url), None, "{url}");
    }
}

#[gpui::test]
async fn startup_without_files_opens_the_empty_window(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let state = sized_state(&dir);
    let urls = ["https://example.com/a.png".to_owned()];
    let startup = cx.update(|cx| open_startup_windows(None, &urls, Some(&state), cx));
    assert!(startup.await);
    assert_eq!(window_sizes(cx), [size_of(ARCHIVES)]);
}

#[gpui::test]
async fn launch_files_open_a_window_each_sized_for_their_kind_instead_of_the_empty_window(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let state = sized_state(&dir);
    let urls = [url(&archive(&dir)), url(&image(&dir))];
    let startup = cx.update(|cx| open_startup_windows(None, &urls, Some(&state), cx));
    assert!(startup.await);
    assert_eq!(window_sizes(cx), [size_of(ARCHIVES), size_of(IMAGES)]);
}

#[gpui::test]
async fn argument_and_launch_files_open_a_window_each(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let state = sized_state(&dir);
    let urls = [url(&archive(&dir))];
    let arg = image(&dir);
    let startup = cx.update(|cx| open_startup_windows(Some(arg), &urls, Some(&state), cx));
    assert!(startup.await);
    assert_eq!(window_sizes(cx), [size_of(IMAGES), size_of(ARCHIVES)]);
}

#[gpui::test]
async fn later_files_open_a_window_each(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let state = sized_state(&dir);
    let startup = cx.update(|cx| open_startup_windows(None, &[], Some(&state), cx));
    assert!(startup.await);
    let urls = ["https://example.com/a.png".to_owned(), url(&image(&dir))];
    cx.update(|cx| open_urls(&urls, Some(&state), cx));
    cx.run_until_parked();
    assert_eq!(window_sizes(cx), [size_of(ARCHIVES), size_of(IMAGES)]);
}
