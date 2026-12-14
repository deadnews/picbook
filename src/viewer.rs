//! The window content: one page fit to the window, all pages in a vertical strip,
//! or the recent books while no book is open.

mod cache;
mod files;
mod single;
mod strip;

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Action, AnyElement, App, Context, Div, ExternalPaths, FocusHandle, KeyBinding,
    ListAlignment, ListOffset, ListScrollEvent, ListState, MouseButton, MouseMoveEvent,
    MouseUpEvent, NavigationDirection, PathPromptOptions, Pixels, Point, SharedString, Size,
    Task, Window, WindowBounds, actions, div, img, list, prelude::*, px, rgb, rgba,
};
use tracing::warn;

use self::single::Wheel;
use crate::book::{Book, Opened, Page};
use crate::decode::{Decoded, Dims};
use crate::key_handler;
use crate::layout::Zoom;
use crate::state::{self, Entry, Files, Position, WindowSize};

actions!(
    picbook,
    [
        NextPage,
        PrevPage,
        NextScreen,
        PrevScreen,
        FirstPage,
        LastPage,
        ToggleMode,
        ToggleGap,
        ToggleFullscreen,
        Rotate,
        ActualSize,
        Open,
        Trash,
        NextBook,
        PrevBook,
        HandlerPrefix,
        Back,
        Quit
    ]
);

/// Runs the key handler with the letter typed after `x`.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = picbook, no_json)]
struct RunHandler {
    letter: char,
}

/// Opens a book listed in the empty window, counted from 0.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = picbook, no_json)]
struct OpenRecent {
    index: usize,
}

const BACKGROUND: u32 = 0x1a_1a1a;
const NOTICE_TEXT: u32 = 0x88_8888;
const HOVERED_TEXT: u32 = 0xcc_cccc;
const TOAST_BACKGROUND: u32 = 0x00_00_00_bb;
const NOTICE_DURATION: Duration = Duration::from_secs(3);
// Pages kept decoded behind and ahead of the current one, as reading goes forward.
const SINGLE_BEHIND: usize = 1;
const SINGLE_AHEAD: usize = 3;
const STRIP_BEHIND: usize = 2;
const STRIP_AHEAD: usize = 4;
/// Rendered beyond the visible part of the strip.
const STRIP_OVERDRAW: f32 = 600.;
const STRIP_GAP: f32 = 4.;
const FALLBACK_SCREEN: Dims = Dims {
    width: 3840,
    height: 2160,
};
const HINT: &str = "Drop an image, folder, or .cbz here, or press o to open a file";
const RECENT_HEADING: &str = "Press a number or click to reopen:";
/// Books listed in the empty window, one per digit key.
const RECENT_BOOKS: usize = 10;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("right", NextPage, None),
        KeyBinding::new("space", NextScreen, None),
        KeyBinding::new("pagedown", NextScreen, None),
        KeyBinding::new("left", PrevPage, None),
        KeyBinding::new("backspace", PrevScreen, None),
        KeyBinding::new("pageup", PrevScreen, None),
        KeyBinding::new("home", FirstPage, None),
        KeyBinding::new("end", LastPage, None),
        KeyBinding::new("m", ToggleMode, None),
        KeyBinding::new("g", ToggleGap, None),
        KeyBinding::new("f", ToggleFullscreen, None),
        KeyBinding::new("ctrl-r", Rotate, None),
        KeyBinding::new("=", ActualSize, None),
        KeyBinding::new("o", Open, None),
        KeyBinding::new("ctrl-delete", Trash, None),
        KeyBinding::new("ctrl-right", NextBook, None),
        KeyBinding::new("ctrl-left", PrevBook, None),
        // Bound alone so that a stray x expires after a second instead of waiting for a letter.
        KeyBinding::new("x", HandlerPrefix, None),
        // Esc after x drops the x, not the book.
        KeyBinding::new("x escape", HandlerPrefix, None),
        KeyBinding::new("escape", Back, None),
        KeyBinding::new("q", Quit, None),
    ]);
    let handler_keys: Vec<KeyBinding> = ('a'..='z')
        .map(|letter| {
            let action = Box::new(RunHandler { letter });
            KeyBinding::load(&format!("x {letter}"), action, None, false, None, cx)
                .expect("x and a letter make a keystroke")
        })
        .collect();
    cx.bind_keys(handler_keys);
    let recent_keys: Vec<KeyBinding> = (0..RECENT_BOOKS)
        .map(|index| {
            let action = Box::new(OpenRecent { index });
            KeyBinding::load(&recent_key(index), action, None, false, None, cx)
                .expect("a digit makes a keystroke")
        })
        .collect();
    cx.bind_keys(recent_keys);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// One page at a time, fit to the window; the wheel turns pages.
    Single,
    /// Pages stacked vertically, fit to the window width; the wheel scrolls.
    Strip,
}

enum Slot {
    /// Dropping the task cancels the decoding.
    Loading(#[expect(dead_code, reason = "held for cancel-on-drop")] Task<()>),
    Ready(Arc<Decoded>),
    Failed(SharedString),
}

enum Drag {
    /// Scrollbar thumb, held this far below its top.
    Thumb { grab: f32 },
    /// Zoomed-in page, last seen at this window position.
    Pan { last: Point<Pixels> },
}

pub struct Viewer {
    book: Option<Book>,
    /// Current page; in strip mode, the topmost visible one.
    index: usize,
    mode: Mode,
    slots: HashMap<usize, Slot>,
    /// Pages kept decoded around the current one.
    keep: Range<usize>,
    /// Last page displayed in single mode, kept on screen while the current one loads.
    shown: Option<Arc<Decoded>>,
    /// Page sizes from image headers, to lay out the strip before decoding.
    dims: Vec<Option<Dims>>,
    dims_task: Option<Task<()>>,
    strip: ListState,
    /// Space between strip pages, in every book.
    gap: bool,
    drag: Option<Drag>,
    /// `None` fits the page into the window.
    zoom: Option<Zoom>,
    /// Clockwise quarter turns of the current page, in single mode.
    turns: u8,
    /// Decoding of the current page at full resolution, for zooming in.
    sharpen: Option<Task<()>>,
    focus: FocusHandle,
    screen: Dims,
    wheel: Wheel,
    title: String,
    /// Books listed in the empty window, most recent first.
    recent: Vec<Entry<Position>>,
    notice: Option<SharedString>,
    /// Clears `notice` when done; an empty window keeps it, as its only content.
    notice_expiry: Option<Task<()>>,
    /// `None` keeps nothing between runs.
    state: Option<Files>,
    window_size: WindowSize,
    /// Whether `window_size` belongs to archives; the empty window counts as one.
    sized_for_archive: bool,
    /// `None` without a config folder.
    key_handler: Option<PathBuf>,
    handler: Option<Task<()>>,
}

impl Viewer {
    pub fn new(
        opened: Option<Opened>,
        state: Option<Files>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);

        let strip = ListState::new(0, ListAlignment::Top, px(STRIP_OVERDRAW)).measure_all();
        // Runs while the list state is borrowed, with the range from before the scroll.
        strip.set_scroll_handler(cx.listener(|_, _: &ListScrollEvent, window, cx| {
            cx.defer_in(window, Self::load_strip);
        }));

        cx.observe_window_bounds(window, |this, window, _| {
            this.window_size = window_size(window.window_bounds());
            this.sized_for_archive = this.book.as_ref().is_none_or(|book| book.is_archive);
            // Keeps the spot within the page as its height follows the width.
            this.strip.remeasure();
        })
        .detach();
        cx.on_release(|this, _| this.save_state()).detach();
        cx.on_app_quit(|this, _| {
            this.save_state();
            async {}
        })
        .detach();

        let scale = window.scale_factor();
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let screen = window.display(cx).map_or(FALLBACK_SCREEN, |display| {
            let size = display.bounds().size;
            Dims {
                width: (size.width.as_f32() * scale).round() as u32,
                height: (size.height.as_f32() * scale).round() as u32,
            }
        });

        let gap = state
            .as_ref()
            .and_then(|files| state::load(&files.settings, state::GAP_KEY))
            .unwrap_or(true);
        let mut viewer = Self {
            book: None,
            index: 0,
            mode: Mode::Single,
            slots: HashMap::new(),
            keep: 0..0,
            shown: None,
            dims: Vec::new(),
            dims_task: None,
            strip,
            gap,
            drag: None,
            zoom: None,
            turns: 0,
            sharpen: None,
            focus,
            screen,
            wheel: Wheel::default(),
            title: String::new(),
            recent: Vec::new(),
            notice: None,
            notice_expiry: None,
            state,
            window_size: window_size(window.window_bounds()),
            sized_for_archive: opened.as_ref().is_none_or(|opened| opened.book.is_archive),
            key_handler: key_handler::path(),
            handler: None,
        };
        match opened {
            Some(opened) => viewer.load_book(opened, window, cx),
            None => viewer.recent = viewer.recent_books(),
        }
        viewer
    }

    fn pages(&self) -> &[Page] {
        self.book.as_ref().map_or(&[], |book| &book.pages)
    }

    fn open_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        match Book::open(path) {
            Ok(opened) => self.load_book(opened, window, cx),
            Err(e) => {
                warn!("{e:#}");
                self.show_notice(format!("{e:#}"), cx);
            }
        }
    }

    fn load_book(&mut self, opened: Opened, window: &mut Window, cx: &mut Context<Self>) {
        self.save_state();
        self.clear(window, cx);
        self.notice = None;
        let Opened { book, start } = opened;
        let count = book.pages.len();
        let position = match start {
            Some(page) => Position {
                page,
                ..Position::default()
            },
            None => self
                .state
                .as_ref()
                .and_then(|files| {
                    state::load::<Position>(&files.positions, &book.source.to_string_lossy())
                })
                .filter(|p| p.page < count)
                .unwrap_or_default(),
        };

        let strip = self
            .state
            .as_ref()
            .and_then(|files| state::load(&files.settings, state::strip_key(book.is_archive)))
            .unwrap_or(book.is_archive);
        self.mode = if strip { Mode::Strip } else { Mode::Single };
        self.dims = vec![None; count];
        self.dims_task = None;
        self.book = Some(book);
        self.load_dims(cx);
        self.reset_strip();
        self.go_to(position.page, window, cx);
        if self.mode == Mode::Strip {
            self.scroll_into_page(position.page, position.share, window);
        }
    }

    /// Saves the position in the book, and the mode and window size for its kind;
    /// a size set for the other kind is not saved.
    fn save_state(&self) {
        let (Some(book), Some(files)) = (&self.book, &self.state) else {
            return;
        };
        let share = match self.mode {
            Mode::Single => 0.,
            Mode::Strip => self.share_into_page(),
        };
        let position = Position {
            page: self.index,
            share,
            pages: Some(book.pages.len()),
        };
        let window_key = state::window_key(book.is_archive);
        let strip_key = state::strip_key(book.is_archive);
        let strip = self.mode == Mode::Strip;
        let saved = state::save(&files.positions, &book.source.to_string_lossy(), &position)
            .and_then(|()| state::save(&files.settings, strip_key, &strip))
            .and_then(|()| {
                if self.sized_for_archive == book.is_archive {
                    state::save(&files.settings, window_key, &self.window_size)
                } else {
                    Ok(())
                }
            });
        if let Err(e) = saved {
            warn!("save state: {e:#}");
        }
    }

    fn go_to(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.unturn(window, cx);
        self.index = index;
        self.zoom = None;
        self.sharpen = None;
        match self.mode {
            Mode::Single => self.load_around(index, SINGLE_BEHIND, SINGLE_AHEAD, window, cx),
            Mode::Strip => {
                self.strip.scroll_to(ListOffset {
                    item_ix: index,
                    offset_in_item: px(0.),
                });
                self.load_strip(window, cx);
            }
        }
        cx.notify();
    }

    fn step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.pages().len().saturating_sub(1);
        let target = self.index.saturating_add_signed(delta).min(last);
        if target != self.index {
            self.go_to(target, window, cx);
        }
    }

    fn next_page(&mut self, _: &NextPage, window: &mut Window, cx: &mut Context<Self>) {
        self.step(1, window, cx);
    }

    fn prev_page(&mut self, _: &PrevPage, window: &mut Window, cx: &mut Context<Self>) {
        self.step(-1, window, cx);
    }

    fn next_screen(&mut self, _: &NextScreen, window: &mut Window, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Single => self.step(1, window, cx),
            Mode::Strip => self.scroll_screen(1., window, cx),
        }
    }

    fn prev_screen(&mut self, _: &PrevScreen, window: &mut Window, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Single => self.step(-1, window, cx),
            Mode::Strip => self.scroll_screen(-1., window, cx),
        }
    }

    fn first_page(&mut self, _: &FirstPage, window: &mut Window, cx: &mut Context<Self>) {
        if self.book.is_some() {
            self.go_to(0, window, cx);
        }
    }

    fn last_page(&mut self, _: &LastPage, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(last) = self.pages().len().checked_sub(1) {
            self.go_to(last, window, cx);
        }
    }

    fn toggle_mode(&mut self, _: &ToggleMode, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = match self.mode {
            Mode::Single => Mode::Strip,
            Mode::Strip => Mode::Single,
        };
        self.clear(window, cx);
        self.load_dims(cx);
        self.reset_strip();
        self.go_to(self.index, window, cx);
    }

    fn prompt_open(window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await
                && let Some(path) = paths.first()
            {
                this.update_in(cx, |this, window, cx| this.open_path(path, window, cx))
                    .ok();
            }
        })
        .detach();
    }

    fn open_recent(
        &mut self,
        action: &OpenRecent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.book.is_none()
            && let Some(path) = self
                .recent
                .get(action.index)
                .map(|book| PathBuf::from(&book.key))
        {
            self.open_path(&path, window, cx);
        }
    }

    /// Saved books that still exist.
    fn recent_books(&self) -> Vec<Entry<Position>> {
        let Some(files) = &self.state else {
            return Vec::new();
        };
        state::entries(&files.positions)
            .into_iter()
            .filter(|book| Path::new(&book.key).exists())
            .take(RECENT_BOOKS)
            .collect()
    }

    fn on_drop(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = paths.paths().first() {
            self.open_path(path, window, cx);
        }
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.drag.is_some() && event.pressed_button != Some(MouseButton::Left) {
            self.end_drag();
        }
        match self.drag {
            Some(Drag::Thumb { grab }) => {
                self.drag_thumb(grab, event.position.y.as_f32(), window, cx);
            }
            Some(Drag::Pan { last }) => self.pan(last, event, window, cx),
            None => {}
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.end_drag();
    }

    /// Leaves the book for the empty window, or quits from there.
    fn back(&mut self, _: &Back, window: &mut Window, cx: &mut Context<Self>) {
        if self.book.is_none() {
            cx.quit();
            return;
        }
        self.save_state();
        self.close_book(window, cx);
    }

    /// Returns to the empty window, keeping no position for the book.
    fn close_book(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear(window, cx);
        self.book = None;
        self.index = 0;
        self.dims = Vec::new();
        self.dims_task = None;
        self.zoom = None;
        self.sharpen = None;
        self.reset_strip();
        self.recent = self.recent_books();
        cx.notify();
    }

    /// Whether a book is open in `mode`; in the other mode, says the key needs `mode`.
    fn in_mode(&mut self, mode: Mode, cx: &mut Context<Self>) -> bool {
        if self.book.is_none() {
            return false;
        }
        if self.mode != mode {
            let name = match mode {
                Mode::Single => "single",
                Mode::Strip => "strip",
            };
            self.show_notice(format!("{name} mode only"), cx);
            return false;
        }
        true
    }

    pub fn show_notice(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.notice = Some(text.into());
        self.notice_expiry = self.book.is_some().then(|| {
            cx.spawn(async |this, cx| {
                cx.background_executor().timer(NOTICE_DURATION).await;
                this.update(cx, |this, cx| {
                    this.notice = None;
                    cx.notify();
                })
                .ok();
            })
        });
        cx.notify();
    }

    fn update_title(&mut self, window: &mut Window) {
        let title = match &self.book {
            Some(book) => {
                let decoded = match self.slots.get(&self.index) {
                    Some(Slot::Ready(decoded)) => Some(decoded.as_ref()),
                    _ => None,
                };
                title(
                    self.index,
                    book.pages.len(),
                    &book.page_name(self.index),
                    decoded,
                )
            }
            None => concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION")).to_owned(),
        };
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
    }

    /// The hint or notice, above the recent books.
    fn render_empty(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let pages: Vec<Option<String>> = self
            .recent
            .iter()
            .map(|book| {
                book.record
                    .and_then(|position| Some(place(position.page, position.pages?)))
            })
            .collect();
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        // Each row stays one element for its hover and click, so the column width is measured.
        let pages_width = pages
            .iter()
            .flatten()
            .map(|page| {
                let run = style.to_run(page.len());
                window
                    .text_system()
                    .layout_line(page, font_size, &[run], None)
                    .width
            })
            .reduce(Pixels::max);
        let books = self
            .recent
            .iter()
            .zip(pages)
            .enumerate()
            .map(|(index, (book, page))| {
                div()
                    .id(index)
                    .flex()
                    .gap_2()
                    .cursor_pointer()
                    .hover(|style| style.text_color(rgb(HOVERED_TEXT)))
                    .child(div().w_4().flex_none().child(recent_key(index)))
                    .when_some(pages_width, |row, width| {
                        row.child(
                            div()
                                .w(width)
                                .flex_none()
                                .whitespace_nowrap()
                                .children(page),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis_start()
                            .child(book.key.clone()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_recent(&OpenRecent { index }, window, cx);
                    }))
            });
        let content = div()
            .max_w_full()
            .p_8()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.notice.clone().unwrap_or(HINT.into()))
            .when(!self.recent.is_empty(), |this| {
                this.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(RECENT_HEADING)
                        .children(books),
                )
            });
        notice(content).into_any_element()
    }
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.update_title(window);
        let content = match (&self.book, self.mode) {
            (None, _) => self.render_empty(window, cx),
            (Some(_), Mode::Single) => self.render_single(window, cx),
            (Some(_), Mode::Strip) => {
                list(self.strip.clone(), cx.processor(Self::render_strip_page))
                    .size_full()
                    .into_any_element()
            }
        };
        let scrollbar = match self.mode {
            Mode::Strip => self.render_scrollbar(cx),
            Mode::Single => None,
        };
        div()
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::next_page))
            .on_action(cx.listener(Self::prev_page))
            .on_action(cx.listener(Self::next_screen))
            .on_action(cx.listener(Self::prev_screen))
            .on_action(cx.listener(Self::first_page))
            .on_action(cx.listener(Self::last_page))
            .on_action(cx.listener(Self::toggle_mode))
            .on_action(cx.listener(Self::toggle_gap))
            .on_action(cx.listener(Self::rotate))
            .on_action(cx.listener(Self::toggle_actual_size))
            .on_action(cx.listener(|_, _: &Open, window, cx| Self::prompt_open(window, cx)))
            .on_action(cx.listener(Self::trash))
            .on_action(cx.listener(Self::next_book))
            .on_action(cx.listener(Self::prev_book))
            .on_action(cx.listener(Self::run_handler))
            .on_action(cx.listener(Self::open_recent))
            .on_action(|_: &ToggleFullscreen, window, _| window.toggle_fullscreen())
            .on_action(cx.listener(Self::back))
            .on_action(|_: &Quit, _, cx| cx.quit())
            .on_drop(cx.listener(Self::on_drop))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::start_pan))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, window, cx| this.step(-1, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _, window, cx| this.step(1, window, cx)),
            )
            .when(self.mode == Mode::Single, |this| {
                this.on_scroll(cx.listener(Self::on_wheel))
            })
            .relative()
            .size_full()
            .bg(rgb(BACKGROUND))
            .child(content)
            .children(scrollbar)
            .children(self.book.as_ref().and(self.notice.clone()).map(toast))
    }
}

/// Tiles stacked into one image `width` logical pixels wide.
#[expect(clippy::cast_precision_loss)]
fn tiles(decoded: &Decoded, width: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .children(decoded.tiles.iter().map(|tile| {
            let size = tile.size(0);
            let height = width * size.height.0 as f32 / size.width.0 as f32;
            img(tile.clone()).w(px(width)).h(px(height))
        }))
}

/// A message over the page.
fn toast(text: SharedString) -> Div {
    div()
        .absolute()
        .bottom_4()
        .w_full()
        .flex()
        .justify_center()
        .child(
            div()
                .px_3()
                .py_1()
                .rounded_md()
                .bg(rgba(TOAST_BACKGROUND))
                .text_color(rgb(NOTICE_TEXT))
                .child(text),
        )
}

fn notice(content: impl IntoElement) -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(rgb(NOTICE_TEXT))
        .child(content)
}

fn window_size(bounds: WindowBounds) -> WindowSize {
    let size = bounds.get_bounds().size;
    WindowSize {
        maximized: matches!(bounds, WindowBounds::Maximized(_)),
        width: size.width.as_f32(),
        height: size.height.as_f32(),
    }
}

fn device_viewport(window: &Window) -> Size<f32> {
    let scale = window.scale_factor();
    window.viewport_size().map(|v| v.as_f32() * scale)
}

/// 1 to 9, then 0, in keyboard order.
fn recent_key(index: usize) -> String {
    ((index + 1) % 10).to_string()
}

/// Window title in the form `[3/5] 1907 x 404 - 196.0 KiB - name.png`.
fn title(index: usize, count: usize, name: &str, decoded: Option<&Decoded>) -> String {
    let position = place(index, count);
    match decoded {
        Some(d) => {
            let size = format_size(d.file_size);
            format!(
                "{position} {} x {} - {size} - {name}",
                d.dims.width, d.dims.height
            )
        }
        None => format!("{position} {name}"),
    }
}

/// Page `index` of `count`, counted from 1: `[3/5]`.
fn place(index: usize, count: usize) -> String {
    format!("[{}/{count}]", index + 1)
}

#[expect(clippy::cast_precision_loss)]
fn format_size(bytes: usize) -> String {
    const KIB: f64 = 1024.;
    let bytes = bytes as f64;
    if bytes < KIB {
        format!("{bytes} B")
    } else if bytes < KIB * KIB {
        format!("{:.1} KiB", bytes / KIB)
    } else {
        format!("{:.1} MiB", bytes / KIB / KIB)
    }
}

#[cfg(test)]
#[path = "viewer_tests.rs"]
mod tests;
