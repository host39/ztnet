//! The log file on Windows and macOS. It holds ZTNET's own errors, never traffic (ADR-004).

use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::sync::Mutex;

const MAX_LOG: u64 = 1 << 20;

/// Writes what this program logs to a file. One that grew large becomes the old one first.
pub fn log_to(path: &Path) -> io::Result<()> {
    if fs::metadata(path).is_ok_and(|log| log.len() > MAX_LOG) {
        fs::rename(path, path.with_extension("old.log"))?;
    }
    let log = File::options().create(true).append(true).open(path)?;
    tracing_subscriber::fmt()
        .with_writer(Mutex::new(log))
        .with_ansi(false)
        .with_max_level(tracing::Level::INFO)
        .init();
    Ok(())
}
