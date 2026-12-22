//! The local sockets of the `ztnet` package: one JSON request per line, one JSON answer.

use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use serde_json::Value;

/// Longer than anything a helper does; joining and resuming wait for tailscaled.
const PATIENCE: Duration = Duration::from_secs(60);

pub fn network(request: &Value) -> Result<Value, String> {
    call("ZTNET_DESKTOP_SOCKET", "/run/ztnet-desktop.sock", request)
}

pub fn firewall(request: &Value) -> Result<Value, String> {
    call("ZTNET_FIREWALL_SOCKET", "/run/ztnet/firewall.sock", request)
}

fn call(variable: &str, socket: &str, request: &Value) -> Result<Value, String> {
    let socket = std::env::var(variable).unwrap_or_else(|_| socket.into());
    let stream = UnixStream::connect(&socket).map_err(|error| match error.kind() {
        ErrorKind::PermissionDenied => {
            "You are not in the ztnet group yet. Sign out of this computer and in again after installing ZTNET.".to_string()
        }
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => {
            "ZTNET's service is not running on this computer.".to_string()
        }
        _ => format!("Cannot reach ZTNET's service: {error}"),
    })?;
    exchange(&stream, request)
        .map_err(|error| format!("ZTNET's service did not answer: {error}"))?
}

fn exchange(mut stream: &UnixStream, request: &Value) -> std::io::Result<Result<Value, String>> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.write_all(format!("{request}\n").as_bytes())?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    let mut answer: Value = serde_json::from_str(&line)?;
    if answer["ok"] == true {
        return Ok(Ok(answer["result"].take()));
    }
    Ok(Err(sentence(
        answer["error"].as_str().unwrap_or("it refused"),
    )))
}

/// The helpers' messages start in lower case, after the command's name.
fn sentence(text: &str) -> String {
    let mut characters = text.chars();
    characters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(characters).collect()
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_answers_and_refusals() {
        for (line, expected) in [
            (
                r#"{"ok":true,"result":{"on":true}}"#,
                Ok(json!({"on": true})),
            ),
            (r#"{"ok":true}"#, Ok(Value::Null)),
            (
                r#"{"ok":false,"error":"no such app"}"#,
                Err("No such app".to_string()),
            ),
        ] {
            let (app, mut helper) = UnixStream::pair().expect("pair");
            writeln!(helper, "{line}").expect("write");
            assert_eq!(
                exchange(&app, &json!({"op": "status"})).expect("exchange"),
                expected
            );
        }
    }
}
