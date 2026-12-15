//! Windows on books: those at startup, then one per file the system asks to open.

use std::path::{Path, PathBuf};

use anyhow::Result;
use gpui::{
    App, AppContext, Bounds, Task, WindowBounds, WindowHandle, WindowOptions, px, size,
};
use tracing::{error, warn};
use url::Url;

use crate::book::{Book, Opened};
use crate::state::{self, Files, WindowSize};
use crate::viewer::Viewer;

/// Opens a window per file in `arg` and `urls`, else the empty window;
/// resolves to whether any opened.
pub fn open_startup_windows(
    arg: Option<PathBuf>,
    urls: &[String],
    state: Option<&Files>,
    cx: &mut App,
) -> Task<bool> {
    let mut paths: Vec<Option<PathBuf>> = arg
        .into_iter()
        .chain(urls.iter().filter_map(|url| file_path(url)))
        .map(Some)
        .collect();
    if paths.is_empty() {
        paths.push(None);
    }
    open_windows(&paths, state, cx)
}

/// Opens a window per file in `urls`, skipping other URLs.
pub fn open_urls(urls: &[String], state: Option<&Files>, cx: &mut App) {
    let paths: Vec<Option<PathBuf>> = urls
        .iter()
        .filter_map(|url| file_path(url))
        .map(Some)
        .collect();
    open_windows(&paths, state, cx).detach();
}

/// Opens a window per path, the empty window for `None`; resolves to whether any opened.
fn open_windows(paths: &[Option<PathBuf>], state: Option<&Files>, cx: &mut App) -> Task<bool> {
    let openings: Vec<_> = paths
        .iter()
        .map(|path| open_window(path.as_deref(), state.cloned(), cx))
        .collect();
    cx.spawn(async move |_| {
        let mut opened = false;
        for opening in openings {
            match opening.await {
                Ok(_) => opened = true,
                Err(e) => error!("open window: {e:#}"),
            }
        }
        opened
    })
}

/// An error opening the book shows in the window.
fn open_window(
    path: Option<&Path>,
    state: Option<Files>,
    cx: &mut App,
) -> Task<Result<WindowHandle<Viewer>>> {
    let (opened, error) = match path.map(Book::open).transpose() {
        Ok(opened) => (opened, None),
        Err(e) => {
            error!("{e:#}");
            (None, Some(format!("{e:#}")))
        }
    };
    let options = WindowOptions {
        window_bounds: Some(window_bounds(opened.as_ref(), state.as_ref(), cx)),
        app_id: Some(env!("CARGO_PKG_NAME").into()),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        cx.new(|cx| {
            let mut viewer = Viewer::new(opened, state, window, cx);
            if let Some(error) = error {
                viewer.show_notice(error, cx);
            }
            viewer
        })
    })
}

fn file_path(url: &str) -> Option<PathBuf> {
    let path = Url::parse(url)
        .ok()
        .filter(|url| url.scheme() == "file")
        .and_then(|url| url.to_file_path().ok());
    if path.is_none() {
        warn!("open {url}: not a file");
    }
    path
}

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

#[cfg(test)]
#[path = "launch_tests.rs"]
mod tests;
