//! Decoded pages around the current one, and their GPU textures.

use std::cmp::Ordering;
use std::mem;
use std::ops::Range;
use std::sync::Arc;

use anyhow::Result;
use gpui::{App, Context, Task, Window};
use tracing::warn;

use super::{Mode, Slot, Viewer};
use crate::decode::{Decoded, Dims, decode};

impl Viewer {
    /// Decodes page `index` alone first, as neighbors slow it 2-3 times; drops the rest.
    pub(super) fn load_around(
        &mut self,
        index: usize,
        behind: usize,
        ahead: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keep = index.saturating_sub(behind)..index + ahead + 1;
        self.evict(keep.clone(), window, cx);
        self.keep = keep;
        self.ensure(index, cx);
        if !matches!(self.slots.get(&index), Some(Slot::Loading(_))) {
            self.ensure_kept(cx);
        }
    }

    fn ensure_kept(&mut self, cx: &mut Context<Self>) {
        for index in self.keep.clone() {
            self.ensure(index, cx);
        }
    }

    /// Starts decoding page `index` unless it is out of range or already started.
    pub(super) fn ensure(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.pages().len() || self.slots.contains_key(&index) {
            return;
        }
        let limit = match self.mode {
            Mode::Single => self.screen,
            Mode::Strip => Dims {
                width: self.screen.width,
                height: u32::MAX,
            },
        };
        let task = self.spawn_decode(index, limit, cx);
        self.slots.insert(index, Slot::Loading(task));
    }

    pub(super) fn spawn_decode(
        &self,
        index: usize,
        limit: Dims,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let page = self.pages()[index].clone();
        let turns = if index == self.index { self.turns } else { 0 };
        cx.spawn(async move |this, cx| {
            let decoded = cx
                .background_executor()
                .spawn(async move { decode(page.read()?, limit, turns) })
                .await;
            this.update(cx, |this, cx| this.decoded(index, decoded, cx))
                .ok();
        })
    }

    fn decoded(&mut self, index: usize, decoded: Result<Decoded>, cx: &mut Context<Self>) {
        match decoded {
            Ok(decoded) => {
                self.slots.insert(index, Slot::Ready(Arc::new(decoded)));
            }
            Err(e) => {
                if let Some(book) = &self.book {
                    warn!("{}: {e:#}", book.page_name(index));
                }
                // A failed sharpening keeps the page decoded before.
                if !matches!(self.slots.get(&index), Some(Slot::Ready(_))) {
                    self.slots
                        .insert(index, Slot::Failed(format!("{e:#}").into()));
                }
            }
        }
        if index == self.index {
            self.ensure_kept(cx);
            // The page may have been zoomed while it loaded.
            self.sharpen(cx);
        }
        self.strip.remeasure_items(index..index + 1);
        cx.notify();
    }

    /// Drops pages outside `keep`, freeing their GPU textures.
    fn evict(&mut self, keep: Range<usize>, window: &mut Window, cx: &mut App) {
        let shown = self.shown.as_ref();
        self.slots.retain(|index, slot| {
            if keep.contains(index) {
                return true;
            }
            if let Slot::Ready(decoded) = slot
                && !shown.is_some_and(|s| Arc::ptr_eq(s, decoded))
            {
                release(decoded, window, cx);
            }
            false
        });
    }

    /// Drops page `index`, freeing its textures unless it is on screen.
    pub(super) fn drop_slot(&mut self, index: usize, window: &mut Window, cx: &mut App) {
        if let Some(Slot::Ready(decoded)) = self.slots.remove(&index)
            && !self
                .shown
                .as_ref()
                .is_some_and(|s| Arc::ptr_eq(s, &decoded))
        {
            release(&decoded, window, cx);
        }
    }

    /// Moves the slots after a page removed from the book onto their new indices.
    pub(super) fn remove_slot(&mut self, removed: usize, window: &mut Window, cx: &mut App) {
        let shown = self.shown.clone();
        for (index, slot) in mem::take(&mut self.slots) {
            match (index.cmp(&removed), slot) {
                (Ordering::Less, slot) => {
                    self.slots.insert(index, slot);
                }
                // Its task would store the page under the old index.
                (Ordering::Greater, Slot::Loading(_)) => {}
                (Ordering::Greater, slot) => {
                    self.slots.insert(index - 1, slot);
                }
                (Ordering::Equal, Slot::Ready(decoded))
                    if !shown.as_ref().is_some_and(|s| Arc::ptr_eq(s, &decoded)) =>
                {
                    release(&decoded, window, cx);
                }
                (Ordering::Equal, _) => {}
            }
        }
    }

    /// Drops every decoded page, as decoded sizes depend on the book and mode.
    pub(super) fn clear(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(shown) = self.shown.take() {
            release(&shown, window, cx);
        }
        self.evict(0..0, window, cx);
    }

    pub(super) fn show(&mut self, decoded: &Arc<Decoded>, window: &mut Window, cx: &mut App) {
        if self.shown.as_ref().is_some_and(|s| Arc::ptr_eq(s, decoded)) {
            return;
        }
        if let Some(old) = self.shown.replace(decoded.clone()) {
            let cached = self
                .slots
                .values()
                .any(|slot| matches!(slot, Slot::Ready(d) if Arc::ptr_eq(d, &old)));
            if !cached {
                release(&old, window, cx);
            }
        }
    }
}

/// GPUI never evicts image textures by itself.
fn release(decoded: &Decoded, window: &mut Window, cx: &mut App) {
    for tile in &decoded.tiles {
        cx.drop_image(tile.clone(), Some(window));
    }
}
