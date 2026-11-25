use std::path::PathBuf;

use clap::Parser;

#[derive(Parser, Debug)]
#[command(version, about)]
pub struct Args {
    /// Image, folder, or `.cbz` / `.zip` archive to open.
    pub path: Option<PathBuf>,
}
