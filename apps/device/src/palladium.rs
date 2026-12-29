//! Connection to the optional Palladium service on Linux. The socket enforces its own group.

use std::ffi::CString;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use nix::errno::Errno;
use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
use nix::unistd::{Group, Uid, User, getgrouplist};
use serde_json::Value;

use crate::control::{MAX_REQUEST, Request, Response};

const SOCKET: &str = "/run/palladium/firewall.sock";
const TIMEOUT: Option<Duration> = Some(Duration::from_secs(12));

/// The desktop helper runs as root for network operations. Its caller must
/// still qualify for the separate Palladium socket's rules.
pub fn desktop_may_use() -> bool {
    let peer = match getsockopt(&io::stdin(), PeerCredentials) {
        Ok(peer) => peer,
        Err(Errno::ENOTSOCK) => return Uid::current().is_root(),
        Err(_) => return false,
    };
    let uid = Uid::from_raw(peer.uid());
    if uid.is_root() {
        return true;
    }
    let Ok(Some(group)) = Group::from_name("palladium") else {
        return false;
    };
    let Ok(Some(user)) = User::from_uid(uid) else {
        return false;
    };
    let Ok(name) = CString::new(user.name) else {
        return false;
    };
    getgrouplist(&name, user.gid).is_ok_and(|groups| groups.contains(&group.gid))
        && (peer.gid() == group.gid.as_raw()
            || process_has_group(peer.pid(), uid.as_raw(), group.gid.as_raw()))
}

/// Match the connecting account with the effective UID reported by procfs
/// before using the process's active supplementary groups.
fn process_has_group(pid: i32, uid: u32, group: u32) -> bool {
    let Ok(status) = fs::read_to_string(format!("/proc/{pid}/status")) else {
        return false;
    };
    let fields = |label| status.lines().find_map(|line| line.strip_prefix(label));
    let owner = fields("Uid:").and_then(|line| line.split_whitespace().nth(1));
    owner.and_then(|text| text.parse().ok()) == Some(uid)
        && fields("Groups:").is_some_and(|line| {
            line.split_whitespace()
                .any(|text| text.parse().ok() == Some(group))
        })
}

/// `None` means the optional service is not running. Authentication and other failures are errors.
fn connect(path: &Path) -> Result<Option<UnixStream>, String> {
    let stream = match UnixStream::connect(path) {
        Ok(stream) => stream,
        Err(error) => match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => return Ok(None),
            io::ErrorKind::PermissionDenied => {
                return Err(
                    "Only members of the palladium group may use the firewall service.".into(),
                );
            }
            _ => {
                return Err(format!(
                    "Cannot reach the Palladium firewall service: {error}"
                ));
            }
        },
    };
    if !getsockopt(&stream, PeerCredentials).is_ok_and(|peer| peer.uid() == 0) {
        return Err("The Palladium socket does not belong to the system service.".into());
    }
    stream
        .set_read_timeout(TIMEOUT)
        .map_err(|error| error.to_string())?;
    stream
        .set_write_timeout(TIMEOUT)
        .map_err(|error| error.to_string())?;
    Ok(Some(stream))
}

pub fn request(request: &Request) -> Result<Option<Value>, String> {
    connect(Path::new(SOCKET))?
        .map(|stream| exchange(stream, request))
        .transpose()
}

fn exchange(mut stream: UnixStream, request: &Request) -> Result<Value, String> {
    let io_error =
        |error: io::Error| format!("Cannot reach the Palladium firewall service: {error}");
    let mut request = serde_json::to_vec(request).map_err(|error| error.to_string())?;
    if request.len() as u64 >= MAX_REQUEST {
        return Err("The firewall request is too large.".into());
    }
    request.push(b'\n');
    stream.write_all(&request).map_err(io_error)?;
    let mut answer = Vec::new();
    BufReader::new(stream)
        .take(MAX_REQUEST + 1)
        .read_until(b'\n', &mut answer)
        .map_err(io_error)?;
    if answer.last() != Some(&b'\n') || answer.len() as u64 > MAX_REQUEST {
        return Err("The firewall service returned an incomplete or oversized response.".into());
    }
    let reply: Response = serde_json::from_slice(&answer).map_err(|error| error.to_string())?;
    if reply.ok {
        Ok(reply.result.unwrap_or(Value::Null))
    } else {
        Err(reply
            .error
            .unwrap_or_else(|| "Palladium refused the request.".into()))
    }
}
