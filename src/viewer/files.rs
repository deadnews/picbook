//! Changes to the files under the book: trash, book switching, and the key handler.

use std::cmp::Ordering;
use std::path::Path;

use gpui::{Context, Window};
use tracing::warn;

use super::{Mode, NextBook, PrevBook, RunHandler, Trash, Viewer};
use crate::book::{Book, Opened};
use crate::key_handler::{self, Stamp};
use crate::listing;

impl Viewer {
    pub(super) fn trash(&mut self, _: &Trash, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(book), Some(page)) = (&self.book, self.pages().get(self.index)) else {
            return;
        };
        let path = page.file().to_path_buf();
        let name = if book.is_archive {
            listing::file_name(&path)
        } else {
            book.page_name(self.index)
        };
        cx.spawn_in(window, async move |this, cx| {
            let target = path.clone();
            let trashed = cx
                .background_executor()
                .spawn(async move { trash::delete(target) })
                .await;
            this.update_in(cx, |this, window, cx| match trashed {
                Ok(()) => this.trashed(&path, &name, window, cx),
                Err(e) => {
                    warn!("trash {name}: {e}");
                    this.show_notice(format!("trash {name}: {e}"), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn next_book(
        &mut self,
        _: &NextBook,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_sibling(true, window, cx);
    }

    pub(super) fn prev_book(
        &mut self,
        _: &PrevBook,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_sibling(false, window, cx);
    }

    fn open_sibling(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(book) = &self.book else { return };
        let kind = if book.is_archive { "archive" } else { "folder" };
        let side = if forward { "next" } else { "previous" };
        match sibling_book(&book.source, book.is_archive, forward) {
            Some(opened) => self.load_book(opened, window, cx),
            None => self.show_notice(format!("no {side} {kind}"), cx),
        }
    }

    pub(super) fn trashed(
        &mut self,
        path: &Path,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.file_gone(path, window, cx);
        self.show_notice(format!("trashed {name}"), cx);
    }

    /// Drops a gone page from the book; a gone archive gives way to its neighbor.
    fn file_gone(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(book) = &self.book {
            if book.is_archive {
                if book.source == path {
                    let next = sibling_book(path, true, true)
                        .or_else(|| sibling_book(path, true, false));
                    self.close_book(window, cx);
                    if let Some(opened) = next {
                        self.load_book(opened, window, cx);
                    }
                }
            } else if let Some(removed) = book.pages.iter().position(|p| p.file() == path) {
                self.remove_page(removed, window, cx);
            }
        }
    }

    pub(super) fn run_handler(
        &mut self,
        action: &RunHandler,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(book) = &self.book else { return };
        if self.handler.as_ref().is_some_and(|task| !task.is_ready()) {
            self.show_notice("key handler is still running", cx);
            return;
        }
        let Some(path) = self.key_handler.clone() else {
            self.show_notice("no config folder for a key handler", cx);
            return;
        };
        let last_visible = match self.mode {
            Mode::Single => self.index,
            Mode::Strip => self.last_visible_page(),
        };
        let env = key_handler::env(book, self.index, last_visible);
        let file = book.pages[self.index].file().to_path_buf();
        let before = key_handler::stamp(&file);
        let letter = action.letter;
        self.handler = Some(cx.spawn_in(window, async move |this, cx| {
            let shown = cx
                .background_executor()
                .spawn(async move { key_handler::run(&path, letter, env) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.reconcile(&file, before, window, cx);
                if let Some(text) = shown {
                    this.show_notice(text, cx);
                }
            })
            .ok();
        }));
    }

    /// Follows a key handler's change to the file under the page: gone, or a rewritten archive.
    fn reconcile(
        &mut self,
        file: &Path,
        before: Option<Stamp>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = key_handler::stamp(file);
        if now.is_none() {
            self.file_gone(file, window, cx);
            return;
        }
        let Some(book) = &self.book else { return };
        if book.is_archive && book.source == file && now != before {
            let share = match self.mode {
                Mode::Single => 0.,
                Mode::Strip => self.share_into_page(),
            };
            match Book::open(file) {
                Ok(opened) => {
                    let page = self.index.min(opened.book.pages.len() - 1);
                    let opened = Opened {
                        start: Some(page),
                        ..opened
                    };
                    self.load_book(opened, window, cx);
                    self.scroll_into_page(page, share, window);
                }
                Err(e) => self.show_notice(format!("{e:#}"), cx),
            }
        }
    }

    /// Keeps the current page, or the one taking the place of a removed current page.
    fn remove_page(&mut self, removed: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(book) = &mut self.book else { return };
        book.pages.remove(removed);
        let count = book.pages.len();
        if count == 0 {
            self.close_book(window, cx);
            return;
        }
        self.dims.remove(removed);
        if self.dims_task.as_ref().is_some_and(|task| !task.is_ready()) {
            // Sizes still being read belong to the old page list.
            self.dims_task = None;
            self.load_dims(cx);
        }
        // Before the slots shift, while the turned page is still at the current index.
        self.unturn(window, cx);
        self.remove_slot(removed, window, cx);
        self.strip.splice(removed..removed + 1, 0);
        let index = if removed < self.index {
            self.index - 1
        } else {
            self.index.min(count - 1)
        };
        self.go_to(index, window, cx);
    }
}

/// The nearest book of the same kind after or before `path` in its folder that opens;
/// the folder may no longer hold `path`.
fn sibling_book(path: &Path, is_archive: bool, forward: bool) -> Option<Opened> {
    let name = listing::file_name(path);
    let dir = path.parent()?;
    let mut books = if is_archive {
        listing::archives(dir)
    } else {
        listing::folders(dir)
    };
    if !forward {
        books.reverse();
    }
    let side = if forward {
        Ordering::Greater
    } else {
        Ordering::Less
    };
    books
        .into_iter()
        .filter(|book| listing::natural_cmp(&listing::file_name(book), &name) == side)
        .find_map(|book| Book::open(&book).inspect_err(|e| warn!("{e:#}")).ok())
}
