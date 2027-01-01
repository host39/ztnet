//! The Linux desktop: apps by their desktop files, programs by ELF files, and the sockets of the
//! `ztnet` package.

mod apps;
mod origin;
pub(crate) mod palladium;
pub mod preview;
mod program;

use std::fs::OpenOptions;
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::sync::LazyLock;
use std::time::Duration;

use rustix::net::sockopt::socket_peercred;

pub use crate::linux::apps::apps;
pub use crate::linux::program::{find_program, resolve};

pub const NOT_ALLOWED: &str = "You are not in the ztnet group yet. Sign out of this computer and in again after installing ZTNET.";

pub fn network(patience: Duration) -> io::Result<UnixStream> {
    connect("ZTNET_DESKTOP_SOCKET", "/run/ztnet-desktop.sock", patience)
}

pub(crate) static FIREWALL: LazyLock<palladium::Client> = LazyLock::new(palladium::Client::default);

pub(crate) fn release_activity(exiting: bool) {
    FIREWALL
        .history
        .release(exiting, || firewall(Duration::from_secs(1)));
}

pub fn firewall(patience: Duration) -> io::Result<UnixStream> {
    let fixture = std::env::var_os("ZTNET_FIREWALL_SOCKET");
    let socket = fixture
        .as_deref()
        .unwrap_or_else(|| "/run/palladium/firewall.sock".as_ref());
    let stream = UnixStream::connect(socket)?;
    if fixture.is_none() && !socket_peercred(&stream)?.uid.is_root() {
        return Err(io::Error::other(
            "The Palladium socket does not belong to the system service.",
        ));
    }
    stream.set_read_timeout(Some(patience))?;
    stream.set_write_timeout(Some(patience))?;
    Ok(stream)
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
