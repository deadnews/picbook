//! Single mode: wheel page turns, zoom, and pan.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollDelta,
    ScrollEvent, Window, div, point, prelude::*, px,
};

use super::{ActualSize, Drag, Mode, Rotate, Slot, Viewer, device_viewport, notice, tiles};
use crate::decode::Dims;
use crate::layout::Zoom;

// Scroll distance of one wheel notch, as GPUI reports it.
const NOTCH_LINES: f32 = 3.;
const NOTCH_PIXELS: f32 = 50.;
/// Zoom factor of one wheel notch.
const ZOOM_STEP: f32 = 1.25;
/// Zoomed-in pages are decoded again at up to this width, the common GPU texture limit.
const SHARP_WIDTH: u32 = 8192;
/// A wheel still for this long starts its next notch afresh.
const WHEEL_IDLE: Duration = Duration::from_secs(1);

/// Wheel motion not yet turned into page steps.
#[derive(Default)]
pub(super) struct Wheel {
    /// Motion past the last step, from -0.5 to 0.5 notches.
    notches: f32,
    moved_at: Option<Instant>,
    forward: bool,
}

impl Wheel {
    /// High-resolution wheels report a notch as a bit more or less than one.
    #[expect(clippy::cast_possible_truncation, reason = "a few notches per event")]
    fn steps(&mut self, notches: f32, now: Instant) -> isize {
        if notches == 0. {
            return 0;
        }
        // Wheel down scrolls content up and moves forward.
        let forward = notches < 0.;
        let resumed = self.forward == forward
            && self
                .moved_at
                .is_some_and(|at| now.duration_since(at) <= WHEEL_IDLE);
        if !resumed {
            self.notches = 0.;
        }
        self.moved_at = Some(now);
        self.forward = forward;
        self.notches += notches;
        let steps = self.notches.round();
        self.notches -= steps;
        -steps as isize
    }
}

impl Viewer {
    pub(super) fn on_wheel(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let notches = match event.delta {
            ScrollDelta::Lines(lines) => lines.y / NOTCH_LINES,
            ScrollDelta::Pixels(pixels) => pixels.y.as_f32() / NOTCH_PIXELS,
        };
        if event.modifiers.control {
            self.zoom_by(ZOOM_STEP.powf(notches), event.position, window, cx);
            return;
        }
        let steps = self.wheel.steps(notches, cx.background_executor().now());
        self.step(steps, window, cx);
    }

    fn zoom_by(
        &mut self,
        factor: f32,
        cursor: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dims) = self.shown.as_ref().map(|d| d.dims) else {
            return;
        };
        let (viewport, scale) = (device_viewport(window), window.scale_factor());
        let cursor = point(
            cursor.x.as_f32() * scale - viewport.width / 2.,
            cursor.y.as_f32() * scale - viewport.height / 2.,
        );
        let zoom = self.zoom.unwrap_or_else(|| Zoom::fit(dims, viewport));
        self.zoom = zoom.zoom_by(factor, cursor, dims, viewport);
        self.sharpen(cx);
        cx.notify();
    }

    #[expect(
        clippy::float_cmp,
        reason = "`actual_size` sets the scale to exactly 1"
    )]
    pub(super) fn toggle_actual_size(
        &mut self,
        _: &ActualSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode != Mode::Single {
            return;
        }
        let Some(dims) = self.shown.as_ref().map(|d| d.dims) else {
            return;
        };
        if self.zoom.is_some_and(|zoom| zoom.scale == 1.) {
            self.zoom = None;
        } else {
            let viewport = device_viewport(window);
            let zoom = self.zoom.unwrap_or_else(|| Zoom::fit(dims, viewport));
            self.zoom = Some(zoom.actual_size(dims, viewport));
            self.sharpen(cx);
        }
        cx.notify();
    }

    /// Decodes the current page again at full resolution when zooming in needs it.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub(super) fn sharpen(&mut self, cx: &mut Context<Self>) {
        let (Some(zoom), Some(Slot::Ready(decoded))) =
            (self.zoom, self.slots.get(&self.index))
        else {
            return;
        };
        let decoded_width = decoded.tiles[0].size(0).width.0 as u32;
        let needed = (decoded.dims.width as f32 * zoom.scale).ceil() as u32;
        let sharpest = decoded.dims.width.min(SHARP_WIDTH);
        if self.sharpen.is_none() && decoded_width < needed.min(sharpest) {
            let limit = Dims {
                width: SHARP_WIDTH,
                height: u32::MAX,
            };
            self.sharpen = Some(self.spawn_decode(self.index, limit, cx));
        }
    }

    pub(super) fn rotate(&mut self, _: &Rotate, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode != Mode::Single || self.book.is_none() {
            return;
        }
        self.turns = (self.turns + 1) % 4;
        self.zoom = None;
        self.sharpen = None;
        self.drop_slot(self.index, window, cx);
        self.ensure(self.index, cx);
        cx.notify();
    }

    /// Drops the turned current page, so that it decodes upright again.
    pub(super) fn unturn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.turns != 0 {
            self.turns = 0;
            self.drop_slot(self.index, window, cx);
        }
    }

    pub(super) fn start_pan(
        &mut self,
        event: &MouseDownEvent,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        if self.mode == Mode::Single && self.zoom.is_some() {
            self.drag = Some(Drag::Pan {
                last: event.position,
            });
        }
    }

    pub(super) fn pan(
        &mut self,
        last: Point<Pixels>,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drag = Some(Drag::Pan {
            last: event.position,
        });
        let (Some(zoom), Some(decoded)) = (self.zoom, &self.shown) else {
            return;
        };
        let scale = window.scale_factor();
        let delta = point(
            (event.position.x - last.x).as_f32() * scale,
            (event.position.y - last.y).as_f32() * scale,
        );
        self.zoom = Some(zoom.pan_by(delta, decoded.dims, device_viewport(window)));
        cx.notify();
    }

    #[expect(clippy::cast_precision_loss)]
    pub(super) fn render_single(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.slots.get(&self.index) {
            Some(Slot::Ready(decoded)) => {
                let decoded = decoded.clone();
                self.show(&decoded, window, cx);
            }
            Some(Slot::Failed(error)) => return notice(error.clone()).into_any_element(),
            Some(Slot::Loading(_)) | None => {}
        }
        let Some(decoded) = &self.shown else {
            return div().into_any_element();
        };
        let (viewport, scale) = (device_viewport(window), window.scale_factor());
        let zoom = self
            .zoom
            .unwrap_or_else(|| Zoom::fit(decoded.dims, viewport));
        let zoom = zoom.clamped(decoded.dims, viewport);
        let width = decoded.dims.width as f32 * zoom.scale;
        let height = decoded.dims.height as f32 * zoom.scale;
        let left = (viewport.width - width) / 2. + zoom.center.x;
        let top = (viewport.height - height) / 2. + zoom.center.y;
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .child(
                tiles(decoded, width / scale)
                    .absolute()
                    .left(px(left / scale))
                    .top(px(top / scale)),
            )
            .into_any_element()
    }
}
