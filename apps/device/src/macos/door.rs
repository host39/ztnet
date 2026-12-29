//! The way to Tailscale's local API, which differs between its three kinds on macOS: the app from
//! Tailscale's site, the one from the App Store, and `tailscaled` alone. The two apps listen on a
//! port of this computer and leave the port and a token where only people who may use them can
//! read it, for programs like this one (`safesocket_darwin.go` upstream).

use std::fs;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

/// Where the app from Tailscale's site leaves its port and tokens.
const SITE_APP: &str = "/Library/Tailscale";
const TAILSCALED: &str = "/var/run/tailscaled.socket";
/// The name of the App Store app's proof file, before `<port>-<token>`.
const STORE_PROOF: &str = ".tailscale.ipn.macos/sameuserproof-";

pub trait Stream: Read + Write {}

impl<S: Read + Write> Stream for S {}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Door {
    port: u16,
    token: String,
}

/// The connection, and the header line that signs a request in.
pub fn tailscaled(patience: Duration) -> io::Result<(Box<dyn Stream>, String)> {
    if let Some(opened) = site_app(Path::new(SITE_APP)).and_then(|door| door.open(patience)) {
        return Ok(opened);
    }
    match UnixStream::connect(TAILSCALED) {
        Ok(stream) => {
            stream.set_read_timeout(Some(patience))?;
            return Ok((Box::new(stream), String::new()));
        }
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::ConnectionRefused
            ) => {}
        Err(error) => return Err(error),
    }
    store_app(patience)
        .ok_or_else(|| io::Error::other("the Tailscale app is not installed or not running"))
}

impl Door {
    /// None when nothing listens: the files of an app that ended stay.
    fn open(&self, patience: Duration) -> Option<(Box<dyn Stream>, String)> {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).ok()?;
        stream.set_read_timeout(Some(patience)).ok()?;
        let password = STANDARD.encode(format!(":{}", self.token));
        Some((
            Box::new(stream),
            format!("Authorization: Basic {password}\r\n"),
        ))
    }
}

/// `ipnport` is a link that names the port. Administrators may read the token that changes
/// things, everyone else the one that only reads.
fn site_app(folder: &Path) -> Option<Door> {
    let port = fs::read_link(folder.join("ipnport")).ok()?;
    let port: u16 = port.to_str()?.parse().ok()?;
    ["sameuserproof-", "sameuserproof-ro-"]
        .iter()
        .find_map(|kind| fs::read_to_string(folder.join(format!("{kind}{port}"))).ok())
        .map(|token| Door {
            port,
            token: token.trim().into(),
        })
}

/// The App Store app keeps a file open whose name is the port and the token. Looking for it takes
/// a while, so it is remembered until nothing listens there.
fn store_app(patience: Duration) -> Option<(Box<dyn Stream>, String)> {
    static KNOWN: Mutex<Option<Door>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(opened) = known.as_ref().and_then(|door| door.open(patience)) {
        return Some(opened);
    }
    let user = format!("-u{}", nix::unistd::Uid::current());
    let files = Command::new("/usr/sbin/lsof")
        .args(["-n", "-a", &user, "-c", "IPNExtension", "-F"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    *known = store_proof(&String::from_utf8_lossy(&files.stdout));
    known.as_ref()?.open(patience)
}

fn store_proof(files: &str) -> Option<Door> {
    files.lines().find_map(|line| {
        let (_, proof) = line.split_once(STORE_PROOF)?;
        let (port, token) = proof.split_once('-')?;
        Some(Door {
            port: port.parse().ok()?,
            token: token.into(),
        })
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn reads_what_the_apps_leave() {
        let folder = std::env::temp_dir().join(format!("ztnet-door-{}", std::process::id()));
        fs::create_dir_all(&folder).expect("folder");
        assert_eq!(site_app(&folder), None);
        symlink("41112", folder.join("ipnport")).expect("port");
        let door = |port, token: &str| {
            let token = token.into();
            Some(Door { port, token })
        };
        fs::write(folder.join("sameuserproof-ro-41112"), "reads\n").expect("token");
        assert_eq!(site_app(&folder), door(41112, "reads"));
        fs::write(folder.join("sameuserproof-41112"), "changes\n").expect("token");
        assert_eq!(site_app(&folder), door(41112, "changes"));
        fs::remove_dir_all(&folder).expect("clean");

        let files = "p80\nn/private/var/db\nn/Users/sam/Library/Group Containers/ABC.io.tailscale.ipn.macos/sameuserproof-5000-0a1b\n";
        assert_eq!(store_proof(files), door(5000, "0a1b"));
        assert_eq!(store_proof("p80\n"), None);
    }
}
