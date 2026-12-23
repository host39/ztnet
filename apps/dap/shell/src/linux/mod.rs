//! The Linux desktop: apps by their desktop files, programs by ELF files, and the sockets of the
//! `ztnet` package.

mod apps;
mod origin;
mod program;

use std::fs::OpenOptions;
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::time::Duration;

pub use crate::linux::apps::apps;
pub use crate::linux::program::{find_program, resolve};

pub const NOT_ALLOWED: &str = "You are not in the ztnet group yet. Sign out of this computer and in again after installing ZTNET.";

pub fn network(patience: Duration) -> io::Result<UnixStream> {
    connect("ZTNET_DESKTOP_SOCKET", "/run/ztnet-desktop.sock", patience)
}

pub fn firewall(patience: Duration) -> io::Result<UnixStream> {
    connect(
        "ZTNET_FIREWALL_SOCKET",
        "/run/ztnet/firewall.sock",
        patience,
    )
}

fn connect(variable: &str, socket: &str, patience: Duration) -> io::Result<UnixStream> {
    let socket = std::env::var(variable).unwrap_or_else(|_| socket.into());
    let stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(patience))?;
    Ok(stream)
}

/// How to write a file that only the member reads.
pub fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    options
}
