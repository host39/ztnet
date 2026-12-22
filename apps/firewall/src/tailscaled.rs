//! The client of tailscaled's local API.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

/// tailscaled answers its settings and status at once.
const PATIENCE: Duration = Duration::from_secs(30);

pub fn local_api(method: &str, endpoint: &str, body: Option<&Value>) -> Result<Value, String> {
    request(method, endpoint, body, PATIENCE)
}

/// One request to tailscaled's local API. HTTP/1.0, so the answer ends with the connection.
pub fn request(
    method: &str,
    endpoint: &str,
    body: Option<&Value>,
    patience: Duration,
) -> Result<Value, String> {
    let path = std::env::var_os("ZTNET_TAILSCALED_SOCKET").map_or_else(
        || PathBuf::from("/var/run/tailscale/tailscaled.sock"),
        PathBuf::from,
    );
    let unreachable = |error: io::Error| format!("cannot reach tailscaled: {error}");
    let mut stream = UnixStream::connect(path).map_err(unreachable)?;
    stream
        .set_read_timeout(Some(patience))
        .map_err(unreachable)?;
    let body = body.map(Value::to_string).unwrap_or_default();
    write!(
        stream,
        "{method} /localapi/v0/{endpoint} HTTP/1.0\r\nHost: local-tailscaled.sock\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .map_err(unreachable)?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).map_err(unreachable)?;
    let (head, body) = answer
        .split_once("\r\n\r\n")
        .ok_or("tailscaled closed the connection")?;
    let status = head.split(' ').nth(1).unwrap_or_default();
    if !status.starts_with('2') {
        return Err(format!("tailscaled refused: {}", body.trim()));
    }
    if body.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(body).map_err(|error| format!("tailscaled answered no JSON: {error}"))
}
