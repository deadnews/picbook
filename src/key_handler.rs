//! Key handler: a user script run on `x` and a letter, told about the page by environment.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Seek};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::SystemTime;

use crate::book::{Book, Page};
use crate::listing;

pub fn path() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "key-handler.cmd"
    } else {
        "key-handler"
    };
    Some(dirs::config_dir()?.join(env!("CARGO_PKG_NAME")).join(name))
}

/// Variables for page `index`; page numbers count from 1, as in the title.
pub fn env(book: &Book, index: usize, last_visible: usize) -> Vec<(&'static str, OsString)> {
    let mut env = vec![
        ("PICBOOK_PAGE", (index + 1).to_string().into()),
        (
            "PICBOOK_LAST_VISIBLE_PAGE",
            (last_visible + 1).to_string().into(),
        ),
        ("PICBOOK_PAGE_COUNT", book.pages.len().to_string().into()),
    ];
    match &book.pages[index] {
        Page::Entry { archive, name } => {
            let archive_name = archive.file_stem().unwrap_or_default();
            env.push(("PICBOOK_ARCHIVE", archive.as_os_str().into()));
            env.push(("PICBOOK_ARCHIVE_NAME", archive_name.into()));
            env.push(("PICBOOK_ARCHIVE_ENTRY", name.into()));
            env.push((
                "PICBOOK_PAGE_NAME",
                listing::file_name(Path::new(name)).into(),
            ));
        }
        Page::File(path) => {
            env.push(("PICBOOK_IMAGE", path.into()));
            env.push(("PICBOOK_PAGE_NAME", listing::file_name(path).into()));
        }
    }
    env
}

/// Runs the handler for `letter` and returns the line to show, if any:
/// the first line of its output, or of its errors when it fails.
pub fn run(path: &Path, letter: char, env: Vec<(&'static str, OsString)>) -> Option<String> {
    let output = match run_to_files(path, letter, env) {
        Ok(output) => output,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return Some(format!("no key handler at {}", path.display()));
        }
        Err(e) => return Some(format!("{}: {e}", path.display())),
    };
    let first_line = |bytes: &[u8]| {
        String::from_utf8_lossy(bytes)
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(str::to_owned)
    };
    if output.status.success() {
        first_line(&output.stdout)
    } else {
        first_line(&output.stderr)
            .or_else(|| Some(format!("key handler {letter}: {}", output.status)))
    }
}

/// Output goes to files: programs the handler leaves running would hold pipes open.
fn run_to_files(
    path: &Path,
    letter: char,
    env: Vec<(&'static str, OsString)>,
) -> io::Result<Output> {
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    let mut command = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Without a console to inherit, the script would open a window of its own.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let status = command
        .arg(letter.to_string())
        .envs(env)
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?)
        .status()?;
    Ok(Output {
        status,
        stdout: read_back(&mut stdout)?,
        stderr: read_back(&mut stderr)?,
    })
}

fn read_back(file: &mut File) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.rewind()?;
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Tells a rewritten file from an untouched one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

/// `None` for a missing file.
pub fn stamp(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok()?;
    Some(Stamp {
        modified: meta.modified().ok(),
        len: meta.len(),
    })
}

#[cfg(test)]
#[path = "key_handler_tests.rs"]
mod tests;
