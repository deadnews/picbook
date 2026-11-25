//! State kept between runs, as `value<TAB>key` lines, most recent last.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Oldest entries are dropped beyond this count.
const CAPACITY: usize = 1000;

/// A value stored under a key; its encoding holds no tabs.
pub trait Record: Sized {
    fn encode(&self) -> String;
    fn decode(value: &str) -> Option<Self>;
}

/// Last viewed page, keyed by book path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub page: usize,
    /// How far into the page the strip is scrolled, as a share of its height.
    pub share: f32,
}

/// Window size, keyed by the kind of book.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowSize {
    pub maximized: bool,
    // Size when not maximized, in logical pixels.
    pub width: f32,
    pub height: f32,
}

impl Record for Position {
    fn encode(&self) -> String {
        format!("{} {}", self.page, self.share)
    }

    fn decode(value: &str) -> Option<Self> {
        let (page, share) = value.split_once(' ')?;
        Some(Self {
            page: page.parse().ok()?,
            share: share.parse().ok()?,
        })
    }
}

/// A switch, keyed by its name.
impl Record for bool {
    fn encode(&self) -> String {
        u8::from(*self).to_string()
    }

    fn decode(value: &str) -> Option<Self> {
        match value {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        }
    }
}

impl Record for WindowSize {
    fn encode(&self) -> String {
        format!(
            "{} {} {}",
            u8::from(self.maximized),
            self.width,
            self.height
        )
    }

    fn decode(value: &str) -> Option<Self> {
        let mut fields = value.split(' ');
        let maximized = fields.next()? == "1";
        let width = fields.next()?.parse().ok()?;
        let height = fields.next()?.parse().ok()?;
        Some(Self {
            maximized,
            width,
            height,
        })
    }
}

pub struct Files {
    pub positions: PathBuf,
    pub settings: PathBuf,
}

impl Files {
    pub fn new() -> Option<Self> {
        let dir = dirs::state_dir()
            .or_else(dirs::data_local_dir)?
            .join(env!("CARGO_PKG_NAME"));
        Some(Self {
            positions: dir.join("positions.tsv"),
            settings: dir.join("settings.tsv"),
        })
    }
}

/// Switch for space between strip pages, in every book.
pub const GAP_KEY: &str = "strip.gap";

/// Window size, keyed by the kind of book.
pub fn window_key(is_archive: bool) -> &'static str {
    if is_archive {
        "window.archives"
    } else {
        "window.images"
    }
}

/// Switch for strip mode, keyed by the kind of book.
pub fn strip_key(is_archive: bool) -> &'static str {
    if is_archive {
        "strip.archives"
    } else {
        "strip.images"
    }
}

pub fn load<R: Record>(file: &Path, key: &str) -> Option<R> {
    let text = fs::read_to_string(file).ok()?;
    text.lines()
        .filter_map(split)
        .find(|(_, k)| *k == key)
        .and_then(|(value, _)| R::decode(value))
}

/// Keys of `file`, most recently saved first.
pub fn keys(file: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string(file) else {
        return Vec::new();
    };
    text.lines()
        .rev()
        .filter_map(split)
        .map(|(_, key)| key.to_owned())
        .collect()
}

pub fn save<R: Record>(file: &Path, key: &str, record: &R) -> Result<()> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("read {}", file.display())),
    };
    let mut lines: Vec<&str> = text
        .lines()
        .filter(|line| split(line).is_some_and(|(_, k)| k != key))
        .collect();
    let line = format!("{}\t{key}", record.encode());
    lines.push(&line);
    let kept = &lines[lines.len().saturating_sub(CAPACITY)..];

    let dir = file.parent().context("state file has no folder")?;
    fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    let tmp = file.with_extension("tmp");
    fs::write(&tmp, kept.join("\n") + "\n")
        .with_context(|| format!("write {}", tmp.display()))?;
    fs::rename(&tmp, file).with_context(|| format!("replace {}", file.display()))
}

fn split(line: &str) -> Option<(&str, &str)> {
    line.split_once('\t')
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
