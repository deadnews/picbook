use super::*;

fn dims(width: u32, height: u32) -> Dims {
    Dims { width, height }
}

fn viewport(width: f32, height: f32) -> Size<f32> {
    Size { width, height }
}

#[test]
fn fit_shrinks_to_the_tighter_side() {
    assert_eq!(
        Zoom::fit(dims(4000, 1000), viewport(2000., 2000.)).scale,
        0.5
    );
    assert_eq!(
        Zoom::fit(dims(1000, 4000), viewport(2000., 2000.)).scale,
        0.5
    );
}

#[test]
fn fit_upscales_up_to_limit() {
    assert_eq!(Zoom::fit(dims(320, 240), viewport(960., 2000.)).scale, 3.);
    assert_eq!(Zoom::fit(dims(100, 100), viewport(2000., 2000.)).scale, 4.);
}

#[test]
fn zoom_keeps_point_under_cursor() {
    let (dims, viewport) = (dims(1000, 1000), viewport(1000., 1000.));
    let zoom = Zoom::fit(dims, viewport)
        .zoom_by(2., point(100., -50.), dims, viewport)
        .unwrap();
    assert_eq!(zoom.scale, 2.);
    assert_eq!(zoom.center, point(-100., 50.));
}

#[test]
fn actual_size_keeps_the_point_at_the_viewport_center() {
    let (dims, viewport) = (dims(1000, 1000), viewport(500., 500.));
    let zoom = Zoom {
        scale: 2.,
        center: point(400., -200.),
    };
    let actual = zoom.actual_size(dims, viewport);
    assert_eq!(actual.scale, 1.);
    assert_eq!(actual.center, point(200., -100.));
}

#[test]
fn zoom_centers_axes_smaller_than_viewport() {
    let (dims, viewport) = (dims(1000, 100), viewport(1000., 1000.));
    let zoom = Zoom::fit(dims, viewport)
        .zoom_by(2., point(300., 300.), dims, viewport)
        .unwrap();
    assert_eq!(zoom.center, point(-300., 0.));
}

#[test]
fn zoom_snaps_to_fit_on_reaching_or_crossing_it() {
    let (dims, viewport) = (dims(1000, 1000), viewport(1000., 1000.));
    let fit = Zoom::fit(dims, viewport);
    let zoomed = fit.zoom_by(1.5, point(0., 0.), dims, viewport).unwrap();
    assert_eq!(zoomed.zoom_by(0.5, point(0., 0.), dims, viewport), None);
    let stepped = fit.zoom_by(1.25, point(0., 0.), dims, viewport).unwrap();
    assert_eq!(stepped.zoom_by(0.8, point(0., 0.), dims, viewport), None);
    let below = fit.zoom_by(0.5, point(0., 0.), dims, viewport).unwrap();
    assert_eq!(below.scale, 0.5);
}

#[test]
fn pan_stops_at_image_edges() {
    let (dims, viewport) = (dims(1000, 1000), viewport(1000., 1000.));
    let zoom = Zoom {
        scale: 2.,
        center: point(0., 0.),
    };
    assert_eq!(
        zoom.pan_by(point(900., -100.), dims, viewport).center,
        point(500., -100.)
    );
}

#[test]
fn strip_width_fills_viewport_up_to_limit() {
    assert_eq!(strip_width(dims(4000, 100), 2000.), 2000.);
    assert_eq!(strip_width(dims(320, 100), 2000.), 1280.);
}
