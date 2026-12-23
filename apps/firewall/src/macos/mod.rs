//! ZTNET on macOS (ADR-010, `docs/macos.md`): the network's switch, trusted networks and backups,
//! without a firewall. Everything runs as the member, inside the app: it asks `desktop` for each
//! request of the window and keeps `watch` running. There is no service and nothing runs as root.

mod door;
mod mac;

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::Duration;

use nix::sys::socket::{AddressFamily, SockFlag, SockType, socket};

use crate::cli::say;
use crate::log::log_to;
use crate::macos::mac::Mac;
use crate::{commands, desktop, network};

pub use crate::macos::door::tailscaled;

pub const PLATFORM: &str = "macos";

/// `RTM_NEWADDR`, `RTM_DELADDR` and `RTM_IFINFO`: an address came or went, or a link did.
const CHANGES: [u8; 3] = [0x0c, 0x0d, 0x0e];

const USAGE: &str = "\
Usage: ztnet backup <file|->            Save this Mac's configuration to a new file
       ztnet restore [--yes] <file|->   Replace the configuration with a saved one
       ztnet up | down                  The on/off switch
       ztnet trusted [list | add <name> [--check <host:port>] | remove <name>
                     | on | off | home <pause|exit>]

`ztnet up` and `ztnet down` are the on/off switch, and only you turn it: off stays off on every
network. While the ZTNET app is open and Pause At Home is on (`trusted on`), ZTNET pauses on a
trusted network and resumes on leaving; with it off (`trusted off`) it stays connected there too.
`trusted add` trusts the current network by the router check, the TLS key at the gateway's port
443 unless --check. `home exit` keeps the network on at home and only turns the exit node off
there. The network needs the official Tailscale app. There is no firewall on macOS.";

pub fn run(arguments: &[String]) -> Result<(), String> {
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    if let [] | ["help" | "--help" | "-h"] = words.as_slice() {
        say(USAGE);
        return Ok(());
    }
    // Its files are the member's own, and root's would lock the member out.
    if nix::unistd::Uid::effective().is_root() {
        return Err("run it as yourself, without sudo".into());
    }
    if std::env::var_os("HOME").is_none() {
        return Err("HOME is not set".into());
    }
    let directory = state_directory();
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&directory)
        .map_err(|error| format!("{}: {error}", directory.display()))?;
    match words.as_slice() {
        ["desktop"] => desktop::serve(&Mac),
        ["watch"] => watch(),
        ["firewall", ..] => Err("ZTNET has no firewall on macOS".into()),
        _ => commands::run(arguments, |request| desktop::handle(request, &Mac))
            .unwrap_or_else(|| Err(format!("unknown command: {}\n\n{USAGE}", words.join(" ")))),
    }
}

fn library() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library")
}

pub fn state_directory() -> PathBuf {
    library().join("Application Support/ZTNET")
}

pub fn lock_file() -> PathBuf {
    state_directory().join("trusted.lock")
}

/// A new file that only the member reads.
pub fn create_private(path: &str) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// Pauses and resumes the network until the app that started it ends, which closes standard
/// input.
fn watch() -> Result<(), String> {
    let logs = library().join("Logs");
    fs::create_dir_all(&logs)
        .and_then(|()| log_to(Path::new(&logs.join("ZTNET.log"))))
        .map_err(|error| format!("{}: {error}", logs.display()))?;
    let routes = socket(AddressFamily::Route, SockType::Raw, SockFlag::empty(), None)
        .map_err(|error| format!("cannot follow network changes: {error}"))?;
    let (changed, changes) = channel();
    // One look at the network after the start.
    let _ = changed.send(());
    thread::spawn(move || follow_changes(File::from(routes), &changed));
    thread::spawn(|| {
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
        std::process::exit(0);
    });
    network::follow(&Mac, &changes);
    Err("the system tells about no network changes any more".into())
}

fn follow_changes(mut routes: File, changed: &Sender<()>) {
    let mut message = [0; 2048];
    loop {
        // Its length, its version and its type. After an error something was missed.
        let told = match routes.read(&mut message) {
            Ok(length) => length > 3 && CHANGES.contains(&message[3]),
            Err(error) => {
                tracing::warn!(%error, "trusted.changes.missed");
                thread::sleep(Duration::from_secs(1));
                true
            }
        };
        if told && changed.send(()).is_err() {
            return;
        }
    }
}
