//! What is being viewed: the images below a folder, or inside an archive.

use std::borrow::Cow;
use std::fs::File;
use std::io::{BufReader, Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use zip::ZipArchive;

use crate::decode::{Dims, dimensions};
use crate::listing;

/// JPEG decoders read their whole input, so headers are parsed from the page's start.
const HEADER_BYTES: u64 = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    File(PathBuf),
    Entry { archive: Arc<Path>, name: String },
}

impl Page {
    pub fn read(&self) -> Result<Vec<u8>> {
        self.read_up_to(u64::MAX)
    }

    fn read_up_to(&self, limit: u64) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        match self {
            Self::File(path) => {
                let file =
                    File::open(path).with_context(|| format!("open {}", path.display()))?;
                file.take(limit)
                    .read_to_end(&mut bytes)
                    .with_context(|| format!("read {}", path.display()))?;
            }
            Self::Entry { archive, name } => {
                let mut zip = open_zip(archive)?;
                let entry = zip.by_name(name).with_context(|| format!("find {name}"))?;
                bytes.reserve(usize::try_from(entry.size()).unwrap_or(0));
                entry
                    .take(limit)
                    .read_to_end(&mut bytes)
                    .with_context(|| format!("unpack {name}"))?;
            }
        }
        Ok(bytes)
    }

    /// The image itself, or the archive holding it.
    pub fn file(&self) -> &Path {
        match self {
            Self::File(path) => path,
            Self::Entry { archive, .. } => archive,
        }
    }

    /// Falls back to the whole page when metadata pushes the header past its start.
    pub fn dimensions(&self) -> Result<Dims> {
        dimensions(Cursor::new(self.read_up_to(HEADER_BYTES)?))
            .or_else(|_| dimensions(Cursor::new(self.read()?)))
    }
}

#[derive(Debug)]
pub struct Book {
    pub pages: Vec<Page>,
    /// Folder or archive the pages come from.
    pub source: PathBuf,
    pub is_archive: bool,
}

#[derive(Debug)]
pub struct Opened {
    pub book: Book,
    /// Page of the image that was opened; `None` when a folder or archive was.
    pub start: Option<usize>,
}

impl Book {
    /// Opens a folder, an archive, or an image with the rest of its folder.
    pub fn open(path: &Path) -> Result<Opened> {
        let path = path
            .canonicalize()
            .with_context(|| format!("open {}", path.display()))?;
        if path.is_dir() {
            return Ok(Opened {
                book: Self::folder(path)?,
                start: None,
            });
        }
        if listing::is_archive(&path) {
            return Ok(Opened {
                book: Self::archive(path)?,
                start: None,
            });
        }
        if !listing::is_image(&path) {
            bail!("unsupported file {}", path.display());
        }
        let dir = path
            .parent()
            .context("image has no parent folder")?
            .to_path_buf();
        let mut book = Self::folder(dir)?;
        let image = Page::File(path);
        let start = book
            .pages
            .iter()
            .position(|p| *p == image)
            .unwrap_or_else(|| {
                book.pages.insert(0, image);
                0
            });
        Ok(Opened {
            book,
            start: Some(start),
        })
    }

    /// Page path relative to the book; archive pages start with the archive's file name.
    pub fn page_name(&self, index: usize) -> String {
        match &self.pages[index] {
            Page::File(path) => path
                .strip_prefix(&self.source)
                .unwrap_or(path)
                .display()
                .to_string(),
            Page::Entry { name, .. } => format!("{}/{name}", listing::file_name(&self.source)),
        }
    }

    fn folder(dir: PathBuf) -> Result<Self> {
        let pages: Vec<Page> = listing::walk(&dir).into_iter().map(Page::File).collect();
        if pages.is_empty() {
            bail!("no images in {}", dir.display());
        }
        Ok(Self {
            pages,
            source: dir,
            is_archive: false,
        })
    }

    fn archive(path: PathBuf) -> Result<Self> {
        let zip = open_zip(&path)?;
        let mut names: Vec<String> = zip
            .file_names()
            .map(|name| name.map(Cow::into_owned))
            .collect::<Result<_, _>>()
            .with_context(|| format!("list {}", path.display()))?;
        names.retain(|name| listing::is_image(Path::new(name)));
        if names.is_empty() {
            bail!("no images in {}", path.display());
        }
        names.sort_by(|a, b| listing::natural_cmp(a, b));
        let archive: Arc<Path> = path.as_path().into();
        let pages = names
            .into_iter()
            .map(|name| Page::Entry {
                archive: archive.clone(),
                name,
            })
            .collect();
        Ok(Self {
            pages,
            source: path,
            is_archive: true,
        })
    }
}

fn open_zip(path: &Path) -> Result<ZipArchive<BufReader<File>>> {
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    ZipArchive::new(BufReader::new(file)).with_context(|| format!("read {}", path.display()))
}

#[cfg(test)]
#[path = "book_tests.rs"]
mod tests;
