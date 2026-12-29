//! Connection to the optional Palladium service on Linux. The socket enforces its own group.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
use serde_json::Value;

use crate::control::{MAX_REQUEST, Request, Response};

const SOCKET: &str = "/run/palladium/firewall.sock";
const TIMEOUT: Option<Duration> = Some(Duration::from_secs(12));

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
