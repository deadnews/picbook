// Hides the Windows console window; debug builds keep it for logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod book;
mod decode;
mod key_handler;
mod layout;
mod listing;
mod state;
mod viewer;

use std::env;
use std::path::PathBuf;

use gpui::{App, AppContext, Bounds, WindowBounds, WindowOptions, px, size};
use gpui_platform::application;
use tracing::error;
use tracing::level_filters::LevelFilter;

use crate::book::{Book, Opened};
use crate::state::{Files, WindowSize};
use crate::viewer::Viewer;

fn main() {
    tracing_subscriber::fmt()
        .with_max_level(LevelFilter::WARN)
        .with_target(false)
        .with_writer(std::io::stderr)
        .init();
    return_freed_memory();
    jxl_image_rs_integration::register_image_decoding_hook();

    let path = env::args_os().nth(1).map(PathBuf::from);
    let (opened, error) = match path.as_deref().map(Book::open).transpose() {
        Ok(opened) => (opened, None),
        Err(e) => {
            error!("{e:#}");
            (None, Some(format!("{e:#}")))
        }
    };

    let state = Files::new();
    application().run(move |cx: &mut App| {
        viewer::bind_keys(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let options = WindowOptions {
            window_bounds: Some(window_bounds(opened.as_ref(), state.as_ref(), cx)),
            app_id: Some(env!("CARGO_PKG_NAME").into()),
            ..Default::default()
        };
        let opening = cx.open_window(options, |window, cx| {
            cx.new(|cx| {
                let mut viewer = Viewer::new(opened, state, window, cx);
                if let Some(error) = error {
                    viewer.show_notice(error, cx);
                }
                viewer
            })
        });
        cx.spawn(async move |cx| {
            if let Err(e) = opening.await {
                error!("open window: {e:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}

/// Freed pixel buffers of pages from 0.25 MP up go back to the OS.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const MMAP_THRESHOLD: i32 = 1 << 20;

/// Left alone, glibc raises the threshold to 32 MiB and keeps freed decode buffers.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[expect(unsafe_code, reason = "glibc allocator tuning has no safe binding")]
fn return_freed_memory() {
    // SAFETY: `mallopt` takes no pointers and only changes allocator settings.
    unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, MMAP_THRESHOLD) };
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn return_freed_memory() {}

/// The last size for the book's kind, else maximized; the empty window counts as an archive.
fn window_bounds(opened: Option<&Opened>, state: Option<&Files>, cx: &App) -> WindowBounds {
    let is_archive = opened.is_none_or(|opened| opened.book.is_archive);
    let saved = state.and_then(|files| {
        state::load::<WindowSize>(&files.settings, state::window_key(is_archive))
    });
    let Some(saved) = saved else {
        return WindowBounds::Maximized(Bounds::centered(None, size(px(1280.), px(800.)), cx));
    };
    let bounds = Bounds::centered(None, size(px(saved.width), px(saved.height)), cx);
    if saved.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    }
}
