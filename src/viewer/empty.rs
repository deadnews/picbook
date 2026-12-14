//! The empty window: the hint or a notice, above the recent books.

use std::path::{Path, PathBuf};

use gpui::{AnyElement, Context, Pixels, Window, div, prelude::*, rgb};

use super::{OpenRecent, Viewer, notice, place};
use crate::state::{self, Entry, Position};

const HOVERED_TEXT: u32 = 0xcc_cccc;
const HINT: &str = "Drop an image, folder, or .cbz here, or press o to open a file";
pub(super) const RECENT_HEADING: &str = "Press a number or click to reopen:";
/// Books listed in the empty window, one per digit key.
pub(super) const RECENT_BOOKS: usize = 10;

impl Viewer {
    pub(super) fn open_recent(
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
    pub(super) fn recent_books(&self) -> Vec<Entry<Position>> {
        let Some(files) = &self.state else {
            return Vec::new();
        };
        state::entries(&files.positions)
            .into_iter()
            .filter(|book| Path::new(&book.key).exists())
            .take(RECENT_BOOKS)
            .collect()
    }

    pub(super) fn render_empty(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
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

/// 1 to 9, then 0, in keyboard order.
pub(super) fn recent_key(index: usize) -> String {
    ((index + 1) % 10).to_string()
}
