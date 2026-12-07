//! Page placement math, in device pixels.

use gpui::{Point, Size, point};

use crate::decode::Dims;

/// Images smaller than the window are zoomed in at most this much to fit.
const MAX_UPSCALE: f32 = 4.0;
const MIN_ZOOM: f32 = 0.05;
const MAX_ZOOM: f32 = 16.;
/// Wheel steps in and back out miss the fit scale by rounding.
const FIT_TOLERANCE: f32 = 1e-3;

/// Scale and placement of a page in single mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    /// Display pixels per source pixel.
    pub scale: f32,
    /// Offset of the image center from the viewport center.
    pub center: Point<f32>,
}

impl Zoom {
    /// The whole image, centered.
    pub fn fit(dims: Dims, viewport: Size<f32>) -> Self {
        Self {
            scale: fit_scale(dims, viewport),
            center: point(0., 0.),
        }
    }

    /// Keeps the image point under `cursor`, relative to the viewport center, in place.
    /// Returns `None` on reaching or crossing the fit scale, so zooming back snaps to fit.
    pub fn zoom_by(
        self,
        factor: f32,
        cursor: Point<f32>,
        dims: Dims,
        viewport: Size<f32>,
    ) -> Option<Self> {
        let fit = fit_scale(dims, viewport);
        let scale = (self.scale * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let at_fit = |scale: f32| (scale - fit).abs() <= fit * FIT_TOLERANCE;
        let crossed = (self.scale < fit) != (scale < fit);
        if !at_fit(self.scale) && (crossed || at_fit(scale)) {
            return None;
        }
        let ratio = scale / self.scale;
        let center = point(
            cursor.x - (cursor.x - self.center.x) * ratio,
            cursor.y - (cursor.y - self.center.y) * ratio,
        );
        Some(Self { scale, center }.clamped(dims, viewport))
    }

    /// One source pixel per device pixel, keeping the image point at the viewport center.
    pub fn actual_size(self, dims: Dims, viewport: Size<f32>) -> Self {
        let ratio = 1. / self.scale;
        let center = point(self.center.x * ratio, self.center.y * ratio);
        Self { scale: 1., center }.clamped(dims, viewport)
    }

    pub fn pan_by(self, delta: Point<f32>, dims: Dims, viewport: Size<f32>) -> Self {
        let center = point(self.center.x + delta.x, self.center.y + delta.y);
        Self { center, ..self }.clamped(dims, viewport)
    }

    /// Keeps the image covering the viewport on axes where it is larger, centered otherwise.
    #[expect(clippy::cast_precision_loss)]
    pub fn clamped(self, dims: Dims, viewport: Size<f32>) -> Self {
        let clamp = |center: f32, image: u32, view: f32| {
            let slack = ((image as f32 * self.scale - view) / 2.).max(0.);
            center.clamp(-slack, slack)
        };
        let center = point(
            clamp(self.center.x, dims.width, viewport.width),
            clamp(self.center.y, dims.height, viewport.height),
        );
        Self { center, ..self }
    }
}

#[expect(clippy::cast_precision_loss)]
fn fit_scale(dims: Dims, viewport: Size<f32>) -> f32 {
    (viewport.width / dims.width as f32)
        .min(viewport.height / dims.height as f32)
        .min(MAX_UPSCALE)
}

/// Display width filling `viewport_width`, within the upscale limit.
#[expect(clippy::cast_precision_loss)]
pub fn strip_width(dims: Dims, viewport_width: f32) -> f32 {
    viewport_width.min(dims.width as f32 * MAX_UPSCALE)
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;
