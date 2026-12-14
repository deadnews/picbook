use std::borrow::Cow;
use std::fs::{self, File};
use std::io::{Cursor, Write};
use std::path::PathBuf;
use std::sync::Mutex;

use gpui::{
    Bounds, DevicePixels, Entity, Font, FontId, FontMetrics, FontRun, GlyphId, LineLayout,
    Modifiers, NoopTextSystem, PlatformTextSystem, RenderGlyphParams, ScrollDelta,
    ScrollEvent, TestAppContext, TestDispatcher, TextRenderingMode, VisualTestContext, point,
    size,
};
use image::{ImageFormat, Rgba, RgbaImage};
use tempfile::TempDir;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::empty::RECENT_HEADING;
use super::*;
use crate::listing;

fn dims(width: u32, height: u32) -> Dims {
    Dims { width, height }
}

fn png() -> Vec<u8> {
    let mut bytes = Vec::new();
    RgbaImage::from_pixel(100, 100, Rgba([10, 20, 30, 255]))
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .unwrap();
    bytes
}

fn folder(pages: usize) -> TempDir {
    let root = tempfile::tempdir().unwrap();
    for page in 0..pages {
        fs::write(root.path().join(format!("{page}.png")), png()).unwrap();
    }
    root
}

fn state_files(dir: &Path) -> Files {
    Files {
        positions: dir.join("positions.tsv"),
        settings: dir.join("settings.tsv"),
    }
}

struct Shelf {
    root: TempDir,
    images: PathBuf,
    archive: PathBuf,
}

fn shelf() -> Shelf {
    let root = tempfile::tempdir().unwrap();
    let images = root.path().join("images");
    fs::create_dir(&images).unwrap();
    fs::write(images.join("1.png"), png()).unwrap();
    let archive = root.path().join("book.cbz");
    write_archive(&archive, 1);
    Shelf {
        root,
        images,
        archive,
    }
}

fn wide_folder(pages: usize) -> TempDir {
    let root = tempfile::tempdir().unwrap();
    for page in 0..pages {
        let image = RgbaImage::from_pixel(100, 50, Rgba([10, 20, 30, 255]));
        image.save(root.path().join(format!("{page}.png"))).unwrap();
    }
    root
}

fn write_archive(path: &Path, pages: usize) {
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    for page in 0..pages {
        zip.start_file(format!("{page}.png"), SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&png()).unwrap();
    }
    zip.finish().unwrap();
}

fn archive(pages: usize) -> (TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("book.cbz");
    write_archive(&path, pages);
    (root, path)
}

fn open<'a>(
    path: &Path,
    cx: &'a mut TestAppContext,
) -> (Entity<Viewer>, &'a mut VisualTestContext) {
    let opened = Book::open(path).unwrap();
    let (viewer, cx) =
        cx.add_window_view(|window, cx| Viewer::new(Some(opened), None, window, cx));
    cx.run_until_parked();
    (viewer, cx)
}

fn shown(viewer: &Entity<Viewer>, cx: &mut VisualTestContext) -> Arc<Decoded> {
    viewer.read_with(cx, |viewer, _| viewer.shown.clone().unwrap())
}

fn tile_size(decoded: &Decoded) -> (i32, i32) {
    let size = decoded.tiles[0].size(0);
    (size.width.0, size.height.0)
}

fn in_atlas(decoded: &Decoded, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.has_image_atlas_entry(&decoded.tiles[0]))
}

#[test]
fn title_with_and_without_image_info() {
    let info = Decoded {
        tiles: Vec::new(),
        dims: dims(1907, 404),
        file_size: 200_704,
    };
    assert_eq!(
        title(2, 5, "a.png", Some(&info)),
        "[3/5] 1907 x 404 - 196.0 KiB - a.png"
    );
    assert_eq!(title(0, 1, "a.png", None), "[1/1] a.png");
}

#[test]
fn format_size_picks_unit() {
    assert_eq!(format_size(512), "512 B");
    assert_eq!(format_size(1536), "1.5 KiB");
    assert_eq!(format_size(3 * 1024 * 1024), "3.0 MiB");
}

#[gpui::test]
fn steps_stop_at_first_and_last_page(cx: &mut TestAppContext) {
    let root = folder(3);
    let (viewer, cx) = open(root.path(), cx);
    let index = |cx: &mut VisualTestContext| viewer.read_with(cx, |viewer, _| viewer.index);

    cx.dispatch_action(PrevPage);
    assert_eq!(index(cx), 0);
    cx.dispatch_action(LastPage);
    assert_eq!(index(cx), 2);
    cx.dispatch_action(NextPage);
    assert_eq!(index(cx), 2);
    cx.dispatch_action(FirstPage);
    assert_eq!(index(cx), 0);
}

#[gpui::test]
fn mouse_side_buttons_turn_pages_in_both_modes(cx: &mut TestAppContext) {
    let root = folder(3);
    let (viewer, cx) = open(root.path(), cx);
    let press = |direction, cx: &mut VisualTestContext| {
        let button = MouseButton::Navigate(direction);
        let position = point(px(50.), px(30.));
        cx.simulate_mouse_down(position, button, Modifiers::none());
        cx.simulate_mouse_up(position, button, Modifiers::none());
        viewer.read_with(cx, |viewer, _| viewer.index)
    };

    assert_eq!(press(NavigationDirection::Forward, cx), 1);
    assert_eq!(press(NavigationDirection::Forward, cx), 2);
    assert_eq!(press(NavigationDirection::Back, cx), 1);
    cx.dispatch_action(ToggleMode);
    assert_eq!(press(NavigationDirection::Forward, cx), 2);
    assert_eq!(press(NavigationDirection::Back, cx), 1);
}

#[gpui::test]
fn jump_keeps_shown_page_until_target_decodes(cx: &mut TestAppContext) {
    let root = folder(10);
    let (viewer, cx) = open(root.path(), cx);
    let first = shown(&viewer, cx);
    assert!(in_atlas(&first, cx));

    viewer.update_in(cx, |viewer, window, cx| viewer.go_to(9, window, cx));
    assert!(in_atlas(&first, cx));
    cx.run_until_parked();

    assert!(!Arc::ptr_eq(&shown(&viewer, cx), &first));
    assert!(!in_atlas(&first, cx));
}

#[gpui::test]
fn rotation_turns_the_current_page_until_a_page_turn(cx: &mut TestAppContext) {
    let root = wide_folder(2);
    let (viewer, cx) = open(root.path(), cx);
    let dims_shown = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        let dims = shown(&viewer, cx).dims;
        (dims.width, dims.height)
    };
    cx.simulate_event(ScrollEvent {
        position: point(px(50.), px(30.)),
        delta: ScrollDelta::Lines(point(0., 3.)),
        modifiers: Modifiers::control(),
        ..Default::default()
    });
    assert!(viewer.read_with(cx, |viewer, _| viewer.zoom.is_some()));

    cx.dispatch_action(Rotate);
    assert_eq!(dims_shown(cx), (50, 100));
    assert_eq!(viewer.read_with(cx, |viewer, _| viewer.zoom), None);

    cx.dispatch_action(NextPage);
    assert_eq!(dims_shown(cx), (100, 50));
    cx.dispatch_action(PrevPage);
    assert_eq!(dims_shown(cx), (100, 50));

    cx.dispatch_action(ToggleMode);
    cx.dispatch_action(Rotate);
    assert_eq!(viewer.read_with(cx, |viewer, _| viewer.turns), 0);
}

#[gpui::test]
fn toggle_mode_drops_decoded_pages(cx: &mut TestAppContext) {
    let root = folder(3);
    let (viewer, cx) = open(root.path(), cx);
    let first = shown(&viewer, cx);

    cx.dispatch_action(ToggleMode);
    cx.run_until_parked();

    viewer.read_with(cx, |viewer, _| {
        assert_eq!(viewer.mode, Mode::Strip);
        assert!(viewer.shown.is_none());
        let Some(Slot::Ready(decoded)) = viewer.slots.get(&0) else {
            panic!("page 0 is not decoded again");
        };
        assert!(!Arc::ptr_eq(decoded, &first));
    });
    assert!(!in_atlas(&first, cx));
}

#[gpui::test]
fn mode_is_kept_per_kind_of_book(cx: &mut TestAppContext) {
    let Shelf {
        root,
        images,
        archive,
    } = shelf();
    let other = root.path().join("other.cbz");
    write_archive(&other, 1);
    let files = Some(state_files(root.path()));
    let opened = Book::open(&archive).unwrap();
    let (viewer, cx) =
        cx.add_window_view(|window, cx| Viewer::new(Some(opened), files, window, cx));
    let mode_of = |path: &Path, cx: &mut VisualTestContext| {
        viewer.update_in(cx, |viewer, window, cx| {
            viewer.open_path(path, window, cx);
            viewer.mode
        })
    };

    assert_eq!(viewer.read_with(cx, |viewer, _| viewer.mode), Mode::Strip);
    cx.dispatch_action(ToggleMode);
    assert_eq!(mode_of(&images, cx), Mode::Single);
    cx.dispatch_action(ToggleMode);
    assert_eq!(mode_of(&other, cx), Mode::Single);
    assert_eq!(mode_of(&images.join("1.png"), cx), Mode::Strip);
}

#[gpui::test]
fn window_size_is_saved_only_for_the_kind_it_was_set_for(cx: &mut TestAppContext) {
    let Shelf {
        root,
        images,
        archive,
    } = shelf();
    let settings = state_files(root.path()).settings;
    let files = Some(state_files(root.path()));
    let (viewer, cx) = cx.add_window_view(|window, cx| Viewer::new(None, files, window, cx));
    let open_book = |path: &Path, cx: &mut VisualTestContext| {
        viewer.update_in(cx, |viewer, window, cx| viewer.open_path(path, window, cx));
    };
    let saved = |is_archive| {
        state::load::<WindowSize>(&settings, state::window_key(is_archive))
            .map(|size| (size.width, size.height))
    };

    open_book(&archive, cx);
    open_book(&images, cx);
    open_book(&archive, cx);
    let archive_size = saved(true);
    assert!(archive_size.is_some());
    assert_eq!(saved(false), None);

    open_book(&images, cx);
    cx.simulate_resize(size(px(300.), px(200.)));
    open_book(&archive, cx);
    assert_eq!(
        (saved(true), saved(false)),
        (archive_size, Some((300., 200.)))
    );
}

#[gpui::test]
fn strip_scrolls_on_wheel(cx: &mut TestAppContext) {
    let (_root, path) = archive(10);
    let (viewer, cx) = open(&path, cx);
    let top = |cx: &mut VisualTestContext| {
        viewer.read_with(cx, |viewer, _| {
            (viewer.index, viewer.strip.logical_scroll_top().item_ix)
        })
    };
    assert_eq!(top(cx), (0, 0));

    cx.simulate_event(ScrollEvent {
        position: point(px(100.), px(100.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-2000.))),
        ..Default::default()
    });
    cx.run_until_parked();

    let (index, top) = top(cx);
    assert!(top > 0, "{top}");
    assert_eq!(index, top);
}

fn wheel_down(eighths: usize, cx: &mut VisualTestContext) {
    for _ in 0..eighths {
        cx.simulate_event(ScrollEvent {
            position: point(px(50.), px(30.)),
            delta: ScrollDelta::Lines(point(0., -3. / 8.)),
            ..Default::default()
        });
    }
}

#[gpui::test]
fn wheel_turns_one_page_per_notch_reported_short_or_long(cx: &mut TestAppContext) {
    let root = folder(10);
    let (viewer, cx) = open(root.path(), cx);

    let mut turned = Vec::new();
    for eighths in [7, 9, 9, 7] {
        wheel_down(eighths, cx);
        turned.push(viewer.read_with(cx, |viewer, _| viewer.index));
    }
    assert_eq!(turned, [1, 2, 3, 4]);
}

#[gpui::test]
fn wheel_drops_partial_notches_once_still(cx: &mut TestAppContext) {
    let root = folder(10);
    let (viewer, cx) = open(root.path(), cx);

    for _ in 0..5 {
        wheel_down(7, cx);
        cx.executor().advance_clock(Duration::from_secs(2));
    }
    assert_eq!(viewer.read_with(cx, |viewer, _| viewer.index), 5);
}

#[gpui::test]
fn page_sizes_are_read_only_for_the_strip(cx: &mut TestAppContext) {
    let root = folder(3);
    let (viewer, cx) = open(root.path(), cx);
    let sizes =
        |cx: &mut VisualTestContext| viewer.read_with(cx, |viewer, _| viewer.dims.clone());
    assert_eq!(sizes(cx), [None; 3]);

    cx.dispatch_action(ToggleMode);
    cx.run_until_parked();

    assert_eq!(sizes(cx), [Some(dims(100, 100)); 3]);
}

/// Indices of the decoded pages, sorted, each with whether it is ready.
fn slots(viewer: &Entity<Viewer>, cx: &mut VisualTestContext) -> Vec<(usize, bool)> {
    viewer.read_with(cx, |viewer, _| {
        let mut slots: Vec<(usize, bool)> = viewer
            .slots
            .iter()
            .map(|(index, slot)| (*index, matches!(slot, Slot::Ready(_))))
            .collect();
        slots.sort_unstable();
        slots
    })
}

#[gpui::test]
fn neighbors_wait_for_the_current_page(cx: &mut TestAppContext) {
    let root = folder(10);
    let (viewer, cx) = open(root.path(), cx);

    viewer.update_in(cx, |viewer, window, cx| viewer.go_to(9, window, cx));
    assert_eq!(slots(&viewer, cx), [(9, false)]);
    cx.run_until_parked();

    assert_eq!(slots(&viewer, cx), [(8, true), (9, true)]);
}

#[gpui::test]
fn single_mode_keeps_one_page_behind_and_three_ahead(cx: &mut TestAppContext) {
    let root = folder(10);
    let (viewer, cx) = open(root.path(), cx);

    viewer.update_in(cx, |viewer, window, cx| viewer.go_to(4, window, cx));
    cx.run_until_parked();

    let kept: Vec<usize> = slots(&viewer, cx)
        .into_iter()
        .map(|(index, _)| index)
        .collect();
    assert_eq!(kept, [3, 4, 5, 6, 7]);
}

#[gpui::test]
fn notice_expires_after_the_latest_one_is_shown(cx: &mut TestAppContext) {
    let root = folder(1);
    let (viewer, cx) = open(root.path(), cx);
    let notice =
        |cx: &mut VisualTestContext| viewer.read_with(cx, |viewer, _| viewer.notice.clone());
    let wait = |duration: Duration, cx: &mut VisualTestContext| {
        cx.executor().advance_clock(duration);
        cx.run_until_parked();
    };

    viewer.update(cx, |viewer, cx| viewer.show_notice("first", cx));
    wait(NOTICE_DURATION / 2, cx);
    viewer.update(cx, |viewer, cx| viewer.show_notice("second", cx));
    wait(NOTICE_DURATION / 2, cx);
    assert_eq!(notice(cx), Some("second".into()));

    wait(NOTICE_DURATION / 2, cx);
    assert_eq!(notice(cx), None);
}

#[gpui::test]
fn empty_window_lists_the_newest_books_that_exist_and_0_opens_the_tenth(
    cx: &mut TestAppContext,
) {
    let root = tempfile::tempdir().unwrap();
    let files = state_files(root.path());
    for book in 0..RECENT_BOOKS + 2 {
        let path = root.path().join(format!("{book}.cbz"));
        write_archive(&path, 1);
        state::save(
            &files.positions,
            &path.to_string_lossy(),
            &Position::default(),
        )
        .unwrap();
    }
    let gone = root.path().join("gone.cbz");
    state::save(
        &files.positions,
        &gone.to_string_lossy(),
        &Position::default(),
    )
    .unwrap();

    let files = Some(files);
    cx.update(bind_keys);
    let (viewer, cx) = cx.add_window_view(|window, cx| Viewer::new(None, files, window, cx));

    let listed = viewer.read_with(cx, |viewer, _| {
        let names = viewer
            .recent
            .iter()
            .map(|book| listing::file_name(Path::new(&book.key)));
        names.collect::<Vec<_>>()
    });
    let newest: Vec<String> = (2..RECENT_BOOKS + 2)
        .rev()
        .map(|book| format!("{book}.cbz"))
        .collect();
    assert_eq!(listed, newest);

    cx.simulate_keystrokes("0");
    assert_eq!(source(&viewer, cx).as_deref(), Some("2.cbz"));
}

#[gpui::test]
fn empty_window_opens_recent_books_by_number(cx: &mut TestAppContext) {
    let Shelf {
        root,
        images,
        archive,
    } = shelf();
    let files = state_files(root.path());
    let position = Position::default();
    for book in [&images, &root.path().join("gone.cbz"), &archive] {
        state::save(&files.positions, &book.to_string_lossy(), &position).unwrap();
    }
    let files = Some(files);
    cx.update(bind_keys);
    let (viewer, cx) = cx.add_window_view(|window, cx| Viewer::new(None, files, window, cx));
    assert_eq!(
        viewer.read_with(cx, |viewer, _| viewer
            .recent
            .iter()
            .map(|book| PathBuf::from(&book.key))
            .collect::<Vec<_>>()),
        [archive, images]
    );

    cx.simulate_keystrokes("3");
    assert_eq!(source(&viewer, cx), None);
    cx.simulate_keystrokes("2");
    assert_eq!(source(&viewer, cx).as_deref(), Some("images"));
}

#[gpui::test]
fn empty_window_keeps_its_notice(cx: &mut TestAppContext) {
    let (viewer, cx) = cx.add_window_view(|window, cx| Viewer::new(None, None, window, cx));
    viewer.update(cx, |viewer, cx| viewer.show_notice("error", cx));
    cx.executor().advance_clock(NOTICE_DURATION * 2);
    cx.run_until_parked();

    let notice = viewer.read_with(cx, |viewer, _| viewer.notice.clone());
    assert_eq!(notice, Some("error".into()));
}

/// Removes the page's file as the trash would, then reports it trashed.
fn trash(viewer: &Entity<Viewer>, index: usize, cx: &mut VisualTestContext) {
    let path = viewer.read_with(cx, |viewer, _| viewer.pages()[index].file().to_path_buf());
    fs::remove_file(&path).unwrap();
    viewer.update_in(cx, |viewer, window, cx| {
        viewer.trashed(&path, "name", window, cx);
    });
    cx.run_until_parked();
}

fn source(viewer: &Entity<Viewer>, cx: &mut VisualTestContext) -> Option<String> {
    viewer.read_with(cx, |viewer, _| {
        viewer
            .book
            .as_ref()
            .map(|book| listing::file_name(&book.source))
    })
}

#[gpui::test]
fn trashed_page_gives_way_to_the_next(cx: &mut TestAppContext) {
    let root = folder(4);
    let (viewer, cx) = open(root.path(), cx);
    viewer.update_in(cx, |viewer, window, cx| viewer.go_to(1, window, cx));
    cx.run_until_parked();
    let next = viewer.read_with(cx, |viewer, _| match viewer.slots.get(&2) {
        Some(Slot::Ready(decoded)) => decoded.clone(),
        _ => panic!("page 2 is not decoded"),
    });
    let trashed = shown(&viewer, cx);

    trash(&viewer, 1, cx);

    viewer.read_with(cx, |viewer, _| {
        assert_eq!(viewer.index, 1);
        assert_eq!(viewer.pages().len(), 3);
        assert_eq!(viewer.dims.len(), 3);
        assert_eq!(viewer.strip.item_count(), 3);
        assert!(Arc::ptr_eq(viewer.shown.as_ref().unwrap(), &next));
        assert_eq!(viewer.notice, Some("trashed name".into()));
    });
    assert!(!in_atlas(&trashed, cx));
}

#[gpui::test]
fn trashed_turned_page_gives_way_to_the_next_decoded_ahead(cx: &mut TestAppContext) {
    let root = folder(3);
    let (viewer, cx) = open(root.path(), cx);
    cx.dispatch_action(Rotate);
    cx.run_until_parked();
    let next = viewer.read_with(cx, |viewer, _| match viewer.slots.get(&1) {
        Some(Slot::Ready(decoded)) => decoded.clone(),
        _ => panic!("page 1 is not decoded"),
    });

    trash(&viewer, 0, cx);

    assert!(Arc::ptr_eq(&shown(&viewer, cx), &next));
}

#[gpui::test]
fn removing_an_earlier_page_turns_the_current_one_upright(cx: &mut TestAppContext) {
    let root = wide_folder(3);
    let (viewer, cx) = open(root.path(), cx);
    cx.dispatch_action(LastPage);
    cx.dispatch_action(Rotate);
    cx.run_until_parked();
    assert_eq!(shown(&viewer, cx).dims, dims(50, 100));

    trash(&viewer, 0, cx);

    assert_eq!(viewer.read_with(cx, |viewer, _| viewer.index), 1);
    assert_eq!(shown(&viewer, cx).dims, dims(100, 50));
}

#[gpui::test]
fn trashed_last_page_gives_way_to_the_previous(cx: &mut TestAppContext) {
    let root = folder(3);
    let (viewer, cx) = open(root.path(), cx);
    cx.dispatch_action(LastPage);
    cx.run_until_parked();

    trash(&viewer, 2, cx);

    viewer.read_with(cx, |viewer, _| {
        assert_eq!((viewer.index, viewer.pages().len()), (1, 2));
    });
}

#[gpui::test]
fn trashed_only_page_leaves_the_notice_in_the_empty_window(cx: &mut TestAppContext) {
    let root = folder(1);
    let (viewer, cx) = open(root.path(), cx);

    trash(&viewer, 0, cx);
    cx.executor().advance_clock(NOTICE_DURATION * 2);
    cx.run_until_parked();

    assert_eq!(source(&viewer, cx), None);
    let notice = viewer.read_with(cx, |viewer, _| viewer.notice.clone());
    assert_eq!(notice, Some("trashed name".into()));
}

#[gpui::test]
fn trashed_archive_gives_way_to_the_next_then_the_previous(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    for name in ["1.cbz", "2.cbz", "10.cbz"] {
        write_archive(&root.path().join(name), 1);
    }
    let (viewer, cx) = open(&root.path().join("2.cbz"), cx);

    trash(&viewer, 0, cx);
    assert_eq!(source(&viewer, cx).as_deref(), Some("10.cbz"));
    trash(&viewer, 0, cx);
    assert_eq!(source(&viewer, cx).as_deref(), Some("1.cbz"));
    trash(&viewer, 0, cx);
    assert_eq!(source(&viewer, cx), None);
}

#[gpui::test]
fn gap_toggles_space_between_strip_pages(cx: &mut TestAppContext) {
    let (_root, path) = archive(10);
    let (viewer, cx) = open(&path, cx);
    let length = |cx: &mut VisualTestContext| {
        viewer.read_with(cx, |viewer, _| {
            viewer.strip.max_offset_for_scrollbar().y.as_f32()
        })
    };
    let with_gaps = length(cx);

    cx.dispatch_action(ToggleGap);
    cx.run_until_parked();

    assert_eq!(with_gaps - length(cx), 9. * STRIP_GAP);
}

/// Records every laid-out line: the test platform draws no text.
#[derive(Default)]
struct LaidOut(Mutex<Vec<String>>);

impl PlatformTextSystem for LaidOut {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> anyhow::Result<()> {
        NoopTextSystem.add_fonts(fonts)
    }

    fn all_font_names(&self) -> Vec<String> {
        NoopTextSystem.all_font_names()
    }

    fn font_id(&self, descriptor: &Font) -> anyhow::Result<FontId> {
        NoopTextSystem.font_id(descriptor)
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        NoopTextSystem.font_metrics(font_id)
    }

    fn typographic_bounds(
        &self,
        font_id: FontId,
        glyph: GlyphId,
    ) -> anyhow::Result<Bounds<f32>> {
        NoopTextSystem.typographic_bounds(font_id, glyph)
    }

    fn advance(&self, font_id: FontId, glyph: GlyphId) -> anyhow::Result<Size<f32>> {
        NoopTextSystem.advance(font_id, glyph)
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        NoopTextSystem.glyph_for_char(font_id, ch)
    }

    fn glyph_raster_bounds(
        &self,
        params: &RenderGlyphParams,
    ) -> anyhow::Result<Bounds<DevicePixels>> {
        NoopTextSystem.glyph_raster_bounds(params)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        bounds: Bounds<DevicePixels>,
    ) -> anyhow::Result<(Size<DevicePixels>, Vec<u8>)> {
        NoopTextSystem.rasterize_glyph(params, bounds)
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        self.0.lock().unwrap().push(text.to_owned());
        NoopTextSystem.layout_line(text, font_size, runs)
    }

    fn recommended_rendering_mode(&self, font_id: FontId, size: Pixels) -> TextRenderingMode {
        NoopTextSystem.recommended_rendering_mode(font_id, size)
    }
}

#[test]
fn strip_shows_why_a_page_of_unknown_size_failed() {
    let laid_out = Arc::new(LaidOut::default());
    let mut cx =
        TestAppContext::build_with_text_system(TestDispatcher::new(0), None, laid_out.clone());
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("book.cbz");
    let mut zip = ZipWriter::new(File::create(&path).unwrap());
    zip.start_file("1.png", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"not an image").unwrap();
    zip.finish().unwrap();

    let (viewer, cx) = open(&path, &mut cx);

    let error = viewer.read_with(cx, |viewer, _| match &viewer.slots[&0] {
        Slot::Failed(error) => error.to_string(),
        _ => panic!("the page decoded"),
    });
    assert!(laid_out.0.lock().unwrap().contains(&error), "{error}");
}

#[test]
fn recent_books_follow_a_heading_and_show_their_saved_pages() {
    let laid_out = Arc::new(LaidOut::default());
    let mut cx =
        TestAppContext::build_with_text_system(TestDispatcher::new(0), None, laid_out.clone());
    let Shelf {
        root,
        images,
        archive,
    } = shelf();
    let files = state_files(root.path());
    let counted = Position {
        page: 96,
        share: 0.,
        pages: Some(245),
    };
    state::save(&files.positions, &archive.to_string_lossy(), &counted).unwrap();
    let uncounted = Position::default();
    state::save(&files.positions, &images.to_string_lossy(), &uncounted).unwrap();

    let files = Some(files);
    cx.add_window_view(|window, cx| Viewer::new(None, files, window, cx));
    cx.run_until_parked();

    let laid_out = laid_out.0.lock().unwrap();
    let places: Vec<&String> = laid_out
        .iter()
        .filter(|line| line.starts_with('['))
        .collect();
    assert_eq!(places, ["[97/245]"]);
    assert!(
        laid_out.iter().any(|line| line == RECENT_HEADING),
        "{laid_out:?}"
    );
}

/// Topmost visible page and the share of it scrolled past.
fn spot(viewer: &Entity<Viewer>, cx: &mut VisualTestContext) -> (usize, f32) {
    viewer.read_with(cx, |viewer, _| {
        let top = viewer.strip.logical_scroll_top().item_ix;
        (top, viewer.share_into_page())
    })
}

#[track_caller]
fn assert_spot(viewer: &Entity<Viewer>, expected: (usize, f32), cx: &mut VisualTestContext) {
    let spot = spot(viewer, cx);
    assert!(
        spot.0 == expected.0 && (spot.1 - expected.1).abs() < 1e-3,
        "{spot:?}"
    );
}

#[gpui::test]
fn screen_keys_turn_pages_in_single_mode_and_scroll_through_tall_strip_pages(
    cx: &mut TestAppContext,
) {
    let root = tempfile::tempdir().unwrap();
    for page in 0..2 {
        let image = RgbaImage::from_pixel(100, 400, Rgba([10, 20, 30, 255]));
        image.save(root.path().join(format!("{page}.png"))).unwrap();
    }
    let (viewer, cx) = open(root.path(), cx);
    let index = |cx: &mut VisualTestContext| viewer.read_with(cx, |viewer, _| viewer.index);
    cx.dispatch_action(NextScreen);
    assert_eq!(index(cx), 1);
    cx.dispatch_action(PrevScreen);
    assert_eq!(index(cx), 0);

    cx.dispatch_action(ToggleMode);
    cx.simulate_resize(size(px(100.), px(100.)));
    cx.run_until_parked();
    let page_height = 400. + STRIP_GAP;

    cx.dispatch_action(NextScreen);
    assert_spot(&viewer, (0, 100. / page_height), cx);
    cx.dispatch_action(PrevScreen);
    cx.dispatch_action(PrevScreen);
    assert_spot(&viewer, (0, 0.), cx);
    for _ in 0..10 {
        cx.dispatch_action(NextScreen);
    }
    assert_spot(&viewer, (1, 0.75), cx);
    assert_eq!(index(cx), 1);
}

/// Shows the 100 x 100 pages 100 pixels wide, scrolled halfway into page 2.
fn scroll_halfway_into_page_2(viewer: &Entity<Viewer>, cx: &mut VisualTestContext) {
    cx.simulate_resize(size(px(100.), px(50.)));
    cx.run_until_parked();
    viewer.update_in(cx, |viewer, window, cx| {
        viewer.strip.scroll_to(ListOffset {
            item_ix: 2,
            offset_in_item: px(f32::midpoint(100., STRIP_GAP)),
        });
        viewer.load_strip(window, cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn strip_resize_keeps_the_spot_within_the_page(cx: &mut TestAppContext) {
    let (_root, path) = archive(10);
    let (viewer, cx) = open(&path, cx);
    scroll_halfway_into_page_2(&viewer, cx);

    cx.simulate_resize(size(px(200.), px(50.)));
    cx.run_until_parked();

    assert_spot(&viewer, (2, 0.5), cx);
}

#[gpui::test]
fn strip_spot_survives_a_resize_before_page_sizes_are_read(cx: &mut TestAppContext) {
    let (root, path) = archive(10);
    let files = || Some(state_files(root.path()));
    let opened = Book::open(&path).unwrap();
    let (viewer, saving) =
        cx.add_window_view(|window, cx| Viewer::new(Some(opened), files(), window, cx));
    scroll_halfway_into_page_2(&viewer, saving);
    viewer.read_with(saving, |viewer, _| viewer.save_state());

    let opened = Book::open(&path).unwrap();
    let window = cx.add_window(|window, cx| Viewer::new(Some(opened), files(), window, cx));
    let viewer = window.root(cx).unwrap();
    let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
    cx.simulate_resize(size(px(150.), px(50.)));
    cx.run_until_parked();

    assert_spot(&viewer, (2, 0.5), cx);
}

#[gpui::test]
fn book_keys_step_through_archives_and_stop_at_the_ends(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    for name in ["1.cbz", "2.cbz", "10.cbz"] {
        write_archive(&root.path().join(name), 3);
    }
    let positions = state_files(root.path()).positions;
    let files = Some(state_files(root.path()));
    let opened = Book::open(&root.path().join("2.cbz")).unwrap();
    let (viewer, cx) =
        cx.add_window_view(|window, cx| Viewer::new(Some(opened), files, window, cx));
    let notice =
        |cx: &mut VisualTestContext| viewer.read_with(cx, |viewer, _| viewer.notice.clone());
    cx.dispatch_action(LastPage);

    cx.dispatch_action(NextBook);
    cx.run_until_parked();
    assert_eq!(source(&viewer, cx).as_deref(), Some("10.cbz"));
    let book = dunce::canonicalize(root.path().join("2.cbz")).unwrap();
    let saved = state::load::<Position>(&positions, &book.to_string_lossy());
    assert_eq!(saved.map(|p| p.page), Some(2));

    cx.dispatch_action(NextBook);
    assert_eq!(source(&viewer, cx).as_deref(), Some("10.cbz"));
    assert_eq!(notice(cx), Some("no next archive".into()));

    cx.dispatch_action(PrevBook);
    cx.dispatch_action(PrevBook);
    cx.dispatch_action(PrevBook);
    assert_eq!(source(&viewer, cx).as_deref(), Some("1.cbz"));
    assert_eq!(notice(cx), Some("no previous archive".into()));
}

#[gpui::test]
fn book_keys_step_through_sibling_folders_skipping_those_without_images(
    cx: &mut TestAppContext,
) {
    let root = tempfile::tempdir().unwrap();
    for folder in ["1", "2/sub", "3", "10"] {
        fs::create_dir_all(root.path().join(folder)).unwrap();
    }
    for image in ["1/a.png", "2/sub/a.png", "10/a.png"] {
        fs::write(root.path().join(image), png()).unwrap();
    }
    fs::write(root.path().join("3/notes.txt"), "").unwrap();
    write_archive(&root.path().join("5.cbz"), 1);
    let (viewer, cx) = open(&root.path().join("2"), cx);
    let notice =
        |cx: &mut VisualTestContext| viewer.read_with(cx, |viewer, _| viewer.notice.clone());

    cx.dispatch_action(NextBook);
    assert_eq!(source(&viewer, cx).as_deref(), Some("10"));
    cx.dispatch_action(NextBook);
    assert_eq!(source(&viewer, cx).as_deref(), Some("10"));
    assert_eq!(notice(cx), Some("no next folder".into()));

    cx.dispatch_action(PrevBook);
    assert_eq!(source(&viewer, cx).as_deref(), Some("2"));
    cx.dispatch_action(PrevBook);
    cx.dispatch_action(PrevBook);
    assert_eq!(source(&viewer, cx).as_deref(), Some("1"));
    assert_eq!(notice(cx), Some("no previous folder".into()));
}

#[gpui::test]
fn corrupt_archives_are_skipped_by_book_keys_and_after_trash(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    write_archive(&root.path().join("1.cbz"), 1);
    fs::write(root.path().join("2.cbz"), "not a zip").unwrap();
    write_archive(&root.path().join("3.cbz"), 1);
    let (viewer, cx) = open(&root.path().join("1.cbz"), cx);

    cx.dispatch_action(NextBook);
    assert_eq!(source(&viewer, cx).as_deref(), Some("3.cbz"));
    cx.dispatch_action(PrevBook);
    assert_eq!(source(&viewer, cx).as_deref(), Some("1.cbz"));

    trash(&viewer, 0, cx);
    assert_eq!(source(&viewer, cx).as_deref(), Some("3.cbz"));
}

fn zoom(viewer: &Entity<Viewer>, cx: &mut VisualTestContext) -> Option<Zoom> {
    viewer.read_with(cx, |viewer, _| viewer.zoom)
}

#[gpui::test]
fn equals_toggles_one_to_one_from_a_full_resolution_decode(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let image = RgbaImage::from_pixel(8000, 10, Rgba([10, 20, 30, 255]));
    image.save(root.path().join("wide.png")).unwrap();
    cx.update(bind_keys);
    let (viewer, cx) = open(root.path(), cx);
    cx.simulate_scale_factor_change(1.75);
    cx.run_until_parked();
    assert!(tile_size(&shown(&viewer, cx)).0 < 8000);

    cx.simulate_keystrokes("=");
    cx.run_until_parked();
    assert_eq!(zoom(&viewer, cx).map(|zoom| zoom.scale), Some(1.));
    assert_eq!(tile_size(&shown(&viewer, cx)).0, 8000);

    cx.simulate_keystrokes("=");
    assert_eq!(zoom(&viewer, cx), None);
}

#[gpui::test]
fn one_to_one_shrinks_a_page_upscaled_to_fit(cx: &mut TestAppContext) {
    let root = folder(1);
    let (viewer, cx) = open(root.path(), cx);
    cx.simulate_resize(size(px(400.), px(400.)));
    cx.run_until_parked();
    let fit = viewer.update_in(cx, |_, window, _| {
        Zoom::fit(dims(100, 100), device_viewport(window)).scale
    });
    assert!(fit > 1., "{fit}");

    cx.dispatch_action(ActualSize);
    assert_eq!(zoom(&viewer, cx).map(|zoom| zoom.scale), Some(1.));
    cx.dispatch_action(ActualSize);
    assert_eq!(zoom(&viewer, cx), None);
}

#[gpui::test]
fn page_turn_and_rotation_return_from_one_to_one_to_fit(cx: &mut TestAppContext) {
    let root = folder(2);
    let (viewer, cx) = open(root.path(), cx);

    cx.dispatch_action(ActualSize);
    assert!(zoom(&viewer, cx).is_some());
    cx.dispatch_action(NextPage);
    assert_eq!(zoom(&viewer, cx), None);

    cx.run_until_parked();
    cx.dispatch_action(ActualSize);
    assert!(zoom(&viewer, cx).is_some());
    cx.dispatch_action(Rotate);
    assert_eq!(zoom(&viewer, cx), None);
}

#[gpui::test]
fn one_to_one_pressed_while_the_page_loads_gets_a_full_resolution_decode(
    cx: &mut TestAppContext,
) {
    let root = tempfile::tempdir().unwrap();
    for page in 0..5 {
        let image = RgbaImage::from_pixel(8000, 10, Rgba([10, 20, 30, 255]));
        image.save(root.path().join(format!("{page}.png"))).unwrap();
    }
    let (viewer, cx) = open(root.path(), cx);

    viewer.update_in(cx, |viewer, window, cx| {
        viewer.go_to(4, window, cx);
        viewer.toggle_actual_size(&ActualSize, window, cx);
    });
    cx.run_until_parked();

    assert_eq!(viewer.read_with(cx, |viewer, _| viewer.index), 4);
    assert_eq!(zoom(&viewer, cx).map(|zoom| zoom.scale), Some(1.));
    assert_eq!(tile_size(&shown(&viewer, cx)).0, 8000);
}

#[gpui::test]
fn keys_of_the_other_mode_say_so_and_change_nothing(cx: &mut TestAppContext) {
    let root = folder(2);
    let (viewer, cx) = open(root.path(), cx);
    let gap = |cx: &mut VisualTestContext| viewer.read_with(cx, |viewer, _| viewer.gap);
    let turns = |cx: &mut VisualTestContext| viewer.read_with(cx, |viewer, _| viewer.turns);
    let clear_notice =
        |cx: &mut VisualTestContext| viewer.update(cx, |viewer, _| viewer.notice = None);

    cx.dispatch_action(ToggleGap);
    assert_eq!(notice_of(&viewer, cx), Some("strip mode only".into()));
    assert!(gap(cx));

    cx.dispatch_action(ToggleMode);
    cx.run_until_parked();
    clear_notice(cx);
    cx.dispatch_action(Rotate);
    assert_eq!(notice_of(&viewer, cx), Some("single mode only".into()));
    assert_eq!(turns(cx), 0);

    clear_notice(cx);
    cx.dispatch_action(ActualSize);
    assert_eq!(notice_of(&viewer, cx), Some("single mode only".into()));
    assert_eq!(zoom(&viewer, cx), None);
}

#[gpui::test]
fn keys_of_one_mode_do_nothing_in_the_empty_window(cx: &mut TestAppContext) {
    let (viewer, cx) = cx.add_window_view(|window, cx| Viewer::new(None, None, window, cx));

    cx.dispatch_action(ToggleGap);
    cx.dispatch_action(Rotate);
    cx.dispatch_action(ActualSize);

    let (notice, gap, turns) = viewer.read_with(cx, |viewer, _| {
        (viewer.notice.clone(), viewer.gap, viewer.turns)
    });
    assert_eq!((notice, gap, turns), (None, true, 0));
}

#[gpui::test]
fn zooming_in_and_back_out_refits_on_resize(cx: &mut TestAppContext) {
    let root = folder(1);
    let (viewer, cx) = open(root.path(), cx);
    let wheel = |lines: f32, cx: &mut VisualTestContext| {
        cx.simulate_event(ScrollEvent {
            position: point(px(50.), px(30.)),
            delta: ScrollDelta::Lines(point(0., lines)),
            modifiers: Modifiers::control(),
            ..Default::default()
        });
    };
    cx.simulate_resize(size(px(100.), px(60.)));
    cx.run_until_parked();

    for lines in [3., 3., -3., -3.] {
        wheel(lines, cx);
    }
    assert_eq!(viewer.read_with(cx, |viewer, _| viewer.zoom), None);

    cx.simulate_resize(size(px(150.), px(100.)));
    cx.run_until_parked();
    let (scale, fit) = viewer.update_in(cx, |viewer, window, _| {
        let fit = Zoom::fit(dims(100, 100), device_viewport(window)).scale;
        (viewer.zoom.map_or(fit, |zoom| zoom.scale), fit)
    });
    assert_eq!(scale, fit);
}

/// A key handler script running `body` with `sh`.
#[cfg(unix)]
fn handler_script(dir: &Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("key-handler");
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn set_handler(viewer: &Entity<Viewer>, path: PathBuf, cx: &mut VisualTestContext) {
    viewer.update(cx, |viewer, _| viewer.key_handler = Some(path));
}

fn run_handler(letter: char, cx: &mut VisualTestContext) {
    cx.dispatch_action(RunHandler { letter });
    cx.run_until_parked();
}

fn notice_of(viewer: &Entity<Viewer>, cx: &mut VisualTestContext) -> Option<SharedString> {
    viewer.read_with(cx, |viewer, _| viewer.notice.clone())
}

#[gpui::test]
fn missing_key_handler_is_named_in_a_notice(cx: &mut TestAppContext) {
    let (root, path) = archive(1);
    let (viewer, cx) = open(&path, cx);
    let handler = root.path().join("key-handler");
    set_handler(&viewer, handler.clone(), cx);

    run_handler('a', cx);

    let expected = format!("no key handler at {}", handler.display());
    assert_eq!(notice_of(&viewer, cx), Some(expected.into()));
}

#[gpui::test]
fn escape_leaves_the_book_for_the_recent_list(cx: &mut TestAppContext) {
    cx.update(bind_keys);
    let root = folder(3);
    let state = tempfile::tempdir().unwrap();
    let positions = state_files(state.path()).positions;
    let files = Some(state_files(state.path()));
    let opened = Book::open(root.path()).unwrap();
    let (viewer, cx) =
        cx.add_window_view(|window, cx| Viewer::new(Some(opened), files, window, cx));
    cx.dispatch_action(LastPage);

    cx.simulate_keystrokes("x escape");
    assert!(viewer.read_with(cx, |viewer, _| viewer.book.is_some()));

    cx.simulate_keystrokes("escape");
    let book = dunce::canonicalize(root.path()).unwrap();
    viewer.read_with(cx, |viewer, _| {
        assert!(viewer.book.is_none());
        assert_eq!(
            viewer.recent.first().map(|entry| PathBuf::from(&entry.key)),
            Some(book.clone())
        );
    });
    let saved = state::load::<Position>(&positions, &book.to_string_lossy());
    assert_eq!(saved.map(|position| position.page), Some(2));
}

#[gpui::test]
fn x_and_a_letter_run_the_handler_while_x_alone_expires_and_x_and_other_keys_pass(
    cx: &mut TestAppContext,
) {
    cx.update(bind_keys);
    let (root, path) = archive(2);
    let (viewer, cx) = open(&path, cx);
    set_handler(&viewer, root.path().join("key-handler"), cx);

    cx.simulate_keystrokes("x right");
    cx.run_until_parked();
    assert_eq!(viewer.read_with(cx, |viewer, _| viewer.index), 1);

    cx.simulate_keystrokes("x");
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    cx.simulate_keystrokes("a");
    cx.run_until_parked();
    assert_eq!(notice_of(&viewer, cx), None);

    cx.simulate_keystrokes("x a");
    cx.run_until_parked();
    assert!(notice_of(&viewer, cx).is_some());
}

#[cfg(unix)]
#[gpui::test]
fn handler_output_and_errors_show_their_first_line(cx: &mut TestAppContext) {
    let (root, path) = archive(10);
    let (viewer, cx) = open(&path, cx);
    cx.simulate_resize(size(px(100.), px(250.)));
    cx.run_until_parked();
    let body = r#"[ "$1" = f ] && { echo "failed" >&2; exit 1; }
echo "$1 $PICBOOK_PAGE-$PICBOOK_LAST_VISIBLE_PAGE/$PICBOOK_PAGE_COUNT"; echo more"#;
    set_handler(&viewer, handler_script(root.path(), body), cx);

    run_handler('a', cx);
    assert_eq!(notice_of(&viewer, cx), Some("a 1-3/10".into()));
    run_handler('f', cx);
    assert_eq!(notice_of(&viewer, cx), Some("failed".into()));
}

#[cfg(unix)]
#[gpui::test]
fn handler_is_done_when_its_script_exits(cx: &mut TestAppContext) {
    let (root, path) = archive(1);
    let (viewer, cx) = open(&path, cx);
    let body = "sleep 10 &\necho started";
    set_handler(&viewer, handler_script(root.path(), body), cx);
    let start = std::time::Instant::now();

    run_handler('o', cx);

    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(notice_of(&viewer, cx), Some("started".into()));
}

#[cfg(unix)]
#[gpui::test]
fn a_second_handler_waits_for_the_first(cx: &mut TestAppContext) {
    let (root, path) = archive(1);
    let (viewer, cx) = open(&path, cx);
    set_handler(&viewer, handler_script(root.path(), "echo done"), cx);

    viewer.update_in(cx, |viewer, window, cx| {
        viewer.run_handler(&RunHandler { letter: 'a' }, window, cx);
        viewer.run_handler(&RunHandler { letter: 'b' }, window, cx);
    });
    assert_eq!(
        notice_of(&viewer, cx),
        Some("key handler is still running".into())
    );
    cx.run_until_parked();
    assert_eq!(notice_of(&viewer, cx), Some("done".into()));
}

#[cfg(unix)]
#[gpui::test]
fn archive_removed_by_the_handler_gives_way_to_the_next(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    for name in ["1.cbz", "2.cbz"] {
        write_archive(&root.path().join(name), 1);
    }
    let (viewer, cx) = open(&root.path().join("1.cbz"), cx);
    set_handler(
        &viewer,
        handler_script(root.path(), r#"rm "$PICBOOK_ARCHIVE""#),
        cx,
    );

    run_handler('m', cx);

    assert_eq!(source(&viewer, cx).as_deref(), Some("2.cbz"));
}

#[cfg(unix)]
#[gpui::test]
fn image_removed_by_the_handler_leaves_the_book(cx: &mut TestAppContext) {
    let root = folder(3);
    let scripts = tempfile::tempdir().unwrap();
    let (viewer, cx) = open(root.path(), cx);
    set_handler(
        &viewer,
        handler_script(scripts.path(), r#"rm "$PICBOOK_IMAGE""#),
        cx,
    );

    run_handler('d', cx);

    assert_eq!(viewer.read_with(cx, |viewer, _| viewer.pages().len()), 2);
}

#[cfg(unix)]
#[gpui::test]
fn rewritten_archive_reopens_at_the_same_page_clamped(cx: &mut TestAppContext) {
    let (root, path) = archive(4);
    let shorter = root.path().join("shorter.cbz");
    write_archive(&shorter, 2);
    let (viewer, cx) = open(&path, cx);
    let body = format!(r#"cp '{}' "$PICBOOK_ARCHIVE""#, shorter.display());
    set_handler(&viewer, handler_script(root.path(), &body), cx);
    cx.dispatch_action(LastPage);
    cx.run_until_parked();

    run_handler('c', cx);

    viewer.read_with(cx, |viewer, _| {
        assert_eq!((viewer.index, viewer.pages().len()), (1, 2));
    });
}

#[cfg(unix)]
#[gpui::test]
fn rewritten_archive_keeps_the_spot_within_the_page(cx: &mut TestAppContext) {
    let (root, path) = archive(10);
    let copy = root.path().join("copy.cbz");
    write_archive(&copy, 10);
    let (viewer, cx) = open(&path, cx);
    let body = format!(r#"cp '{}' "$PICBOOK_ARCHIVE""#, copy.display());
    set_handler(&viewer, handler_script(root.path(), &body), cx);
    scroll_halfway_into_page_2(&viewer, cx);

    run_handler('r', cx);

    assert_spot(&viewer, (2, 0.5), cx);
}

#[cfg(unix)]
#[gpui::test]
fn untouched_archive_stays_as_it_is(cx: &mut TestAppContext) {
    let (root, path) = archive(2);
    let (viewer, cx) = open(&path, cx);
    set_handler(&viewer, handler_script(root.path(), "true"), cx);
    let first = |cx: &mut VisualTestContext| {
        viewer.read_with(cx, |viewer, _| match viewer.slots.get(&0) {
            Some(Slot::Ready(decoded)) => decoded.clone(),
            _ => panic!("page 0 is not decoded"),
        })
    };
    let before = first(cx);

    run_handler('n', cx);

    assert!(Arc::ptr_eq(&first(cx), &before));
}
