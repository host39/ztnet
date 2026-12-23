//! The Windows desktop: apps by the Start menu, programs by `.exe` files, and the pipes of ZTNET's
//! service.

mod apps;
mod program;

use std::fs::OpenOptions;
use std::io;
use std::time::Duration;

use ztnet_windows::{FIREWALL_PIPE, NETWORK_PIPE, Stream, connect};

pub use crate::windows::apps::apps;
pub use crate::windows::program::{find_program, resolve};

pub const NOT_ALLOWED: &str = "Only people signed in at this computer may use ZTNET's service.";

pub fn network(patience: Duration) -> io::Result<Stream> {
    connect(NETWORK_PIPE, patience)
}

pub fn firewall(patience: Duration) -> io::Result<Stream> {
    connect(FIREWALL_PIPE, patience)
}

/// A file has the permissions of its folder: the member's own, unless they choose another.
pub fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    options
}
