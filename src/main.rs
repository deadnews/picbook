// Hides the Windows console window; debug builds keep it for logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod book;
mod decode;
mod key_handler;
mod launch;
mod layout;
mod listing;
mod state;
mod viewer;

use std::env;
use std::iter;
use std::path::PathBuf;

use gpui::App;
use gpui_platform::application;
use tracing::level_filters::LevelFilter;

use crate::state::Files;

fn main() {
    tracing_subscriber::fmt()
        .with_max_level(LevelFilter::WARN)
        .with_target(false)
        .with_writer(std::io::stderr)
        .init();
    return_freed_memory();
    jxl_image_rs_integration::register_image_decoding_hook();

    let path = env::args_os().nth(1).map(PathBuf::from);
    let state = Files::new();
    // macOS passes files opened from Finder as URL events, not arguments.
    let (sender, receiver) = async_channel::unbounded();
    let app = application();
    app.on_open_urls(move |urls| {
        sender.try_send(urls).ok();
    });
    app.run(move |cx: &mut App| {
        viewer::bind_keys(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        // Files opened from Finder at launch arrive before this callback runs.
        let launched: Vec<String> = iter::from_fn(|| receiver.try_recv().ok())
            .flatten()
            .collect();
        let startup = launch::open_startup_windows(path, &launched, state.as_ref(), cx);
        cx.spawn(async move |cx| {
            if !startup.await {
                cx.update(|cx| cx.quit());
                return;
            }
            while let Ok(urls) = receiver.recv().await {
                cx.update(|cx| launch::open_urls(&urls, state.as_ref(), cx));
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
