//! Strip mode: page sizes, scrolling, and the scrollbar.

use gpui::{
    AnyElement, Context, ListOffset, MouseButton, MouseDownEvent, Size, Window, div, point,
    prelude::*, px, rgba, size,
};
use tracing::warn;

use super::{
    Drag, Mode, STRIP_AHEAD, STRIP_BEHIND, STRIP_GAP, Slot, ToggleGap, Viewer, notice, tiles,
};
use crate::decode::Dims;
use crate::layout::strip_width;
use crate::state;

// A light fill with a dark outline stays visible over both light and dark pages.
const SCROLLBAR_THUMB: u32 = 0xcc_cc_cc_cc;
const SCROLLBAR_OUTLINE: u32 = 0x00_00_00_80;
const SCROLLBAR_WIDTH: f32 = 12.;
const SCROLLBAR_MIN_THUMB: f32 = 32.;

/// Scrollbar thumb geometry, in window pixels.
struct Thumb {
    track_top: f32,
    track_height: f32,
    top: f32,
    height: f32,
}

impl Viewer {
    /// Strip mode only: it reads the start of every page.
    pub(super) fn load_dims(&mut self, cx: &mut Context<Self>) {
        if self.mode != Mode::Strip || self.dims_task.is_some() {
            return;
        }
        let pages = self.pages().to_vec();
        self.dims_task = Some(cx.spawn(async move |this, cx| {
            let dims = cx
                .background_executor()
                .spawn(async move { pages.iter().map(|p| p.dimensions().ok()).collect() })
                .await;
            this.update(cx, |this, cx| {
                this.dims = dims;
                this.reset_strip();
                cx.notify();
            })
            .ok();
        }));
    }

    /// Lays the strip out anew, keeping the scroll position.
    pub(super) fn reset_strip(&self) {
        let top = self.strip.logical_scroll_top();
        self.strip.reset(self.pages().len());
        self.strip.scroll_to(top);
    }

    /// Scrolls to a share of the page's height, read now so that a resize keeps the share.
    pub(super) fn scroll_into_page(&mut self, index: usize, share: f32, window: &Window) {
        let dims = self.pages()[index].dimensions().ok();
        self.dims[index] = dims;
        let height = dims.map_or(0., |dims| {
            page_size(dims, window).height + self.gap_below(index)
        });
        self.strip.scroll_to(ListOffset {
            item_ix: index,
            offset_in_item: px(height * share.clamp(0., 1.)),
        });
    }

    /// Offset into the topmost visible page, as a share of its height.
    pub(super) fn share_into_page(&self) -> f32 {
        let top = self.strip.logical_scroll_top();
        self.strip
            .bounds_for_item(top.item_ix)
            .filter(|bounds| bounds.size.height > px(0.))
            .map_or(0., |bounds| top.offset_in_item / bounds.size.height)
    }

    pub(super) fn toggle_gap(
        &mut self,
        _: &ToggleGap,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.in_mode(Mode::Strip, cx) {
            return;
        }
        self.gap = !self.gap;
        if let Some(files) = &self.state
            && let Err(e) = state::save(&files.settings, state::GAP_KEY, &self.gap)
        {
            warn!("save state: {e:#}");
        }
        self.strip.remeasure();
        cx.notify();
    }

    /// Scrolls a screen down, or up for a negative `direction`, stopping at the ends.
    pub(super) fn scroll_screen(
        &mut self,
        direction: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let height = self.strip.viewport_bounds().size.height.as_f32();
        let top = -self.strip.scroll_px_offset_for_scrollbar().y.as_f32();
        let target = top + direction * height;
        self.strip
            .set_offset_from_scrollbar(point(px(0.), px(-target)));
        self.load_strip(window, cx);
    }

    /// Decodes the pages around the topmost visible page of the strip.
    pub(super) fn load_strip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let top = self.strip.logical_scroll_top().item_ix;
        self.index = top.min(self.pages().len().saturating_sub(1));
        self.load_around(top, STRIP_BEHIND, STRIP_AHEAD, window, cx);
        cx.notify();
    }

    /// The last page at least partly in the strip's viewport.
    pub(super) fn last_visible_page(&self) -> usize {
        let bottom = self.strip.viewport_bounds().bottom();
        let top = self.strip.logical_scroll_top().item_ix;
        (top..self.pages().len())
            .take_while(|&index| {
                self.strip
                    .bounds_for_item(index)
                    .is_some_and(|bounds| bounds.top() < bottom)
            })
            .last()
            .unwrap_or(top)
    }

    fn thumb(&self) -> Option<Thumb> {
        let track = self.strip.viewport_bounds();
        let track_height = track.size.height.as_f32();
        let max = self.strip.max_offset_for_scrollbar().y.as_f32();
        if max <= 0. || track_height <= 0. {
            return None;
        }
        let height = (track_height * track_height / (max + track_height))
            .clamp(SCROLLBAR_MIN_THUMB.min(track_height), track_height);
        let offset = -self.strip.scroll_px_offset_for_scrollbar().y.as_f32();
        let top = (track_height - height) * (offset / max).clamp(0., 1.);
        Some(Thumb {
            track_top: track.origin.y.as_f32(),
            track_height,
            top,
            height,
        })
    }

    fn on_scrollbar_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thumb) = self.thumb() else { return };
        let y = event.position.y.as_f32() - thumb.track_top;
        let on_thumb = (thumb.top..thumb.top + thumb.height).contains(&y);
        let grab = if on_thumb {
            y - thumb.top
        } else {
            thumb.height / 2.
        };
        self.drag = Some(Drag::Thumb { grab });
        self.strip.scrollbar_drag_started();
        self.drag_thumb(grab, event.position.y.as_f32(), window, cx);
        cx.stop_propagation();
    }

    pub(super) fn end_drag(&mut self) {
        if let Some(Drag::Thumb { .. }) = self.drag.take() {
            self.strip.scrollbar_drag_ended();
        }
    }

    pub(super) fn drag_thumb(
        &mut self,
        grab: f32,
        y: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thumb) = self.thumb() else { return };
        let free = thumb.track_height - thumb.height;
        if free <= 0. {
            return;
        }
        let fraction = ((y - thumb.track_top - grab) / free).clamp(0., 1.);
        let max = self.strip.max_offset_for_scrollbar().y.as_f32();
        self.strip
            .set_offset_from_scrollbar(point(px(0.), px(-max * fraction)));
        self.load_strip(window, cx);
    }

    pub(super) fn render_strip_page(
        &mut self,
        index: usize,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> AnyElement {
        let slot = self.slots.get(&index);
        let dims = match slot {
            Some(Slot::Ready(decoded)) => Some(decoded.dims),
            _ => self.dims.get(index).copied().flatten(),
        };
        let size = dims.map(|dims| page_size(dims, window));
        let height = size.map_or(window.viewport_size().height, |size| px(size.height));
        let page = div().w_full().h(height).flex().justify_center();
        let page = match (slot, size) {
            (Some(Slot::Ready(decoded)), Some(size)) => page.child(tiles(decoded, size.width)),
            (Some(Slot::Failed(error)), _) => page.child(notice(error.clone())),
            _ => page,
        };
        div()
            .w_full()
            .pb(px(self.gap_below(index)))
            .child(page)
            .into_any_element()
    }

    fn gap_below(&self, index: usize) -> f32 {
        if self.gap && index + 1 < self.pages().len() {
            STRIP_GAP
        } else {
            0.
        }
    }

    pub(super) fn render_scrollbar(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let thumb = self.thumb()?;
        Some(
            div()
                .id("scrollbar")
                .absolute()
                .top_0()
                .right_0()
                .h_full()
                .w(px(SCROLLBAR_WIDTH))
                .on_mouse_down(MouseButton::Left, cx.listener(Self::on_scrollbar_down))
                .child(
                    div()
                        .absolute()
                        .top(px(thumb.top))
                        .right(px(3.))
                        .w(px(SCROLLBAR_WIDTH - 6.))
                        .h(px(thumb.height))
                        .rounded_full()
                        .bg(rgba(SCROLLBAR_THUMB))
                        .border_1()
                        .border_color(rgba(SCROLLBAR_OUTLINE)),
                )
                .into_any_element(),
        )
    }
}

/// A page fit to the window width, in logical pixels.
#[expect(clippy::cast_precision_loss)]
fn page_size(dims: Dims, window: &Window) -> Size<f32> {
    let scale = window.scale_factor();
    let width = strip_width(dims, window.viewport_size().width.as_f32() * scale) / scale;
    size(width, width * dims.height as f32 / dims.width as f32)
}
