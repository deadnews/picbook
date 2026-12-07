//! Folder listings in natural order, dotfiles skipped: images below, books beside.

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};

use tracing::warn;

const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "jxl", "bmp", "tif", "tiff"];
const ARCHIVE_EXTENSIONS: &[&str] = &["cbz", "zip"];

pub fn is_image(path: &Path) -> bool {
    has_extension(path, IMAGE_EXTENSIONS)
}

pub fn is_archive(path: &Path) -> bool {
    has_extension(path, ARCHIVE_EXTENSIONS)
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| extensions.iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

/// Natural order: `2.png` before `10.png`.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    alphanumeric_sort::compare_str(a, b)
}

/// All images below `dir`, recursively.
pub fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut images = Vec::new();
    let mut ancestors = Vec::new();
    walk_into(dir, &mut ancestors, &mut images);
    images
}

fn walk_into(dir: &Path, ancestors: &mut Vec<PathBuf>, images: &mut Vec<PathBuf>) {
    // Symlinked folders may loop back to an ancestor.
    let Ok(real) = dir.canonicalize() else { return };
    if ancestors.contains(&real) {
        return;
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            warn!("read {}: {e}", dir.display());
            return;
        }
    };
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    for path in entries.filter_map(|entry| entry.ok().map(|e| e.path())) {
        if file_name(&path).starts_with('.') {
            continue;
        }
        if path.is_dir() {
            dirs.push(path);
        } else if is_image(&path) {
            files.push(path);
        }
    }
    let by_name = |a: &PathBuf, b: &PathBuf| natural_cmp(&file_name(a), &file_name(b));
    files.sort_by(by_name);
    dirs.sort_by(by_name);

    images.append(&mut files);
    ancestors.push(real);
    for sub in dirs {
        walk_into(&sub, ancestors, images);
    }
    ancestors.pop();
}

/// Archives in `dir`, in natural order.
pub fn archives(dir: &Path) -> Vec<PathBuf> {
    entries(dir, |path| is_archive(path) && path.is_file())
}

/// Folders in `dir`, in natural order.
pub fn folders(dir: &Path) -> Vec<PathBuf> {
    entries(dir, Path::is_dir)
}

fn entries(dir: &Path, keep: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            warn!("read {}: {e}", dir.display());
            return Vec::new();
        }
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| !file_name(path).starts_with('.') && keep(path))
        .collect();
    paths.sort_by(|a, b| natural_cmp(&file_name(a), &file_name(b)));
    paths
}

pub fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_default(|n| n.to_string_lossy().into_owned())
}

#[cfg(test)]
#[path = "listing_tests.rs"]
mod tests;
