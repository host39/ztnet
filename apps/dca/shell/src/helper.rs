//! ZTNET's service, over two local sockets or pipes, on macOS a program of the app: one JSON
//! request per line, one JSON answer.

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::time::Duration;

use serde_json::Value;

use crate::platform;

/// Longer than anything a helper does; joining and resuming wait for tailscaled.
const PATIENCE: Duration = Duration::from_secs(60);

pub fn network(request: &Value) -> Result<Value, String> {
    call(platform::network(PATIENCE), request)
}

#[cfg(windows)]
pub fn firewall(request: &Value) -> Result<Value, String> {
    call(platform::firewall(PATIENCE), request)
}

#[cfg(target_os = "linux")]
pub fn firewall(request: &Value) -> Result<Value, String> {
    let stream =
        platform::firewall(Duration::from_secs(12)).map_err(|error| match error.kind() {
            ErrorKind::NotFound | ErrorKind::ConnectionRefused => {
                "The Palladium firewall service is not running.".into()
            }
            ErrorKind::PermissionDenied => {
                "Only members of the palladium group may use the firewall service.".into()
            }
            _ => format!("Cannot reach Palladium: {error}"),
        })?;
    exchange(stream, request).map_err(|error| format!("Palladium did not answer: {error}"))?
}

fn call(stream: std::io::Result<impl Read + Write>, request: &Value) -> Result<Value, String> {
    let stream = stream.map_err(|error| match error.kind() {
        ErrorKind::PermissionDenied => platform::NOT_ALLOWED.to_string(),
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => {
            "ZTNET's service is not running on this computer.".to_string()
        }
        _ => format!("Cannot reach ZTNET's service: {error}"),
    })?;
    exchange(stream, request).map_err(|error| format!("ZTNET's service did not answer: {error}"))?
}

fn exchange(
    mut stream: impl Read + Write,
    request: &Value,
) -> std::io::Result<Result<Value, String>> {
    stream.write_all(format!("{request}\n").as_bytes())?;
    let mut line = String::new();
    let limit = 2 * 1024 * 1024;
    BufReader::new(stream)
        .take(limit + 1)
        .read_line(&mut line)?;
    if !line.ends_with('\n') || line.len() as u64 > limit {
        return Err(std::io::Error::new(
            ErrorKind::InvalidData,
            "Incomplete response.",
        ));
    }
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
    use std::io::Cursor;

    use serde_json::json;

    use super::*;

    struct Helper {
        asked: Vec<u8>,
        answer: Cursor<String>,
    }

    impl Read for Helper {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.answer.read(buffer)
        }
    }

    impl Write for Helper {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.asked.write(bytes)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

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
            let mut helper = Helper {
                asked: Vec::new(),
                answer: Cursor::new(format!("{line}\n")),
            };
            let answer = exchange(&mut helper, &json!({"op": "status"})).expect("exchange");
            assert_eq!(answer, expected);
            assert_eq!(helper.asked, b"{\"op\":\"status\"}\n");
        }
    }
}
