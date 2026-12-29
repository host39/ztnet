//! The client of tailscaled's local API.

use std::io::{self, Read, Write};
use std::time::Duration;

use serde_json::Value;

use crate::platform;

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
    let unreachable = |error: io::Error| format!("cannot reach tailscaled: {error}");
    let (mut stream, authorization) = platform::tailscaled(patience).map_err(unreachable)?;
    let body = body.map(Value::to_string).unwrap_or_default();
    write!(
        stream,
        "{method} /localapi/v0/{endpoint} HTTP/1.0\r\nHost: local-tailscaled.sock\r\n{authorization}Content-Length: {}\r\n\r\n{body}",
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
