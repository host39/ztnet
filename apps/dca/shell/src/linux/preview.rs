//! The unprivileged process can preview the selected file. It cannot apply it.
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::MAX_BACKUP;

const DEVICE: &str = "/usr/libexec/ztnet/ztnet-device";
const UNAVAILABLE: &str =
    "Could not preview versioned rules. Check that the Linux ZTNET package is up to date.";
const INVALID: &str = "Choose a valid ZTNET backup.";
const TIMEOUT: Duration = Duration::from_secs(20);
static GENERATION: AtomicU64 = AtomicU64::new(0);

const LIFETIME: Duration = Duration::from_secs(5);
static SELECTION: Mutex<Option<Selection>> = Mutex::new(None);

struct Selection {
    handle: String,
    text: String,
    generation: u64,
    expires: Instant,
}

pub fn epoch() -> u64 {
    GENERATION.load(Ordering::SeqCst)
}

pub fn cancel() {
    let mut slot = SELECTION.lock().unwrap();
    GENERATION.fetch_add(1, Ordering::SeqCst);
    *slot = None;
}

/// Check the opened descriptor. A named pipe must not wait for a writer before this check.
pub fn regular(path: &Path) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags, open};
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOCTTY;
    let file = File::from(open(path, flags, Mode::empty())?);
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("Choose a regular backup file."));
    }
    Ok(file)
}

#[derive(Deserialize)]
struct Header {
    version: u64,
    firewall: Option<Value>,
}

fn version(text: &str) -> Result<u64, String> {
    if text.len() as u64 > MAX_BACKUP || !text.trim_start().starts_with('{') {
        return Err(INVALID.into());
    }
    let header: Header = serde_json::from_str(text).map_err(|_| INVALID)?;
    match header.version {
        1 if header.firewall.is_none_or(|rules| {
            rules
                .as_object()
                .is_some_and(|fields| fields.len() == 1 && fields.contains_key("apps"))
        }) =>
        {
            Ok(1)
        }
        2 => Ok(2),
        _ => Err(INVALID.into()),
    }
}

/// Keep versioned policy out of the generic privileged preview and restore route.
pub fn network(request: &Value) -> Result<(), String> {
    if matches!(request["op"].as_str(), Some("preview" | "restore"))
        && version(request["backup"].as_str().ok_or(INVALID)?)? != 1
    {
        return Err("Use the Linux terminal to restore versioned rules.".into());
    }
    Ok(())
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Preview {
    created: String,
    changes: Vec<String>,
    skipped: Vec<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Reply {
    PreviewOnly { preview: Preview, mixed: bool },
    Unavailable { message: String },
}

/// The chooser itself can take focus. Start the frontend focus check after it returns.
pub fn select(text: String, opened: u64) -> Result<Value, String> {
    use rustix::rand::{GetRandomFlags, getrandom};
    if version(&text)? == 1 {
        return Ok(Value::String(text));
    }
    let mut bytes = [0; 16];
    if getrandom(&mut bytes, GetRandomFlags::empty()).map_err(|_| UNAVAILABLE)? != bytes.len() {
        return Err(UNAVAILABLE.into());
    }
    let handle = format!("{:032x}", u128::from_be_bytes(bytes));
    let mut slot = SELECTION.lock().unwrap();
    if epoch() != opened {
        return Ok(Value::Null);
    }
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    // Clear an abandoned selection even if the webview never requests the preview.
    thread::Builder::new()
        .spawn(move || {
            thread::sleep(LIFETIME);
            let mut slot = SELECTION.lock().unwrap();
            if slot.as_ref().is_some_and(|s| s.generation == generation) {
                *slot = None;
            }
        })
        .map_err(|_| UNAVAILABLE)?;
    *slot = Some(Selection {
        handle: handle.clone(),
        text,
        generation,
        expires: Instant::now() + LIFETIME,
    });
    Ok(serde_json::json!({"handle": handle}))
}

fn take(handle: &str) -> Option<Selection> {
    let mut slot = SELECTION.lock().unwrap();
    if slot.as_ref()?.handle != handle {
        return None;
    }
    slot.take().filter(|s| Instant::now() < s.expires)
}

pub fn preview(handle: &str, focused: impl Fn() -> bool) -> Result<Option<Value>, String> {
    let Some(selection) = take(handle) else {
        return Ok(None);
    };
    let active = || epoch() == selection.generation;
    if !active() || !focused() {
        return Ok(None);
    }
    let mut command = Command::new(DEVICE);
    command.arg("desktop-preview");
    let result = run(command, selection.text.as_bytes(), TIMEOUT, active);
    if !active() || !focused() {
        return Ok(None);
    }
    match result.map_err(|_| UNAVAILABLE)? {
        Reply::Unavailable { message } => Err(message),
        reply => serde_json::to_value(reply)
            .map(Some)
            .map_err(|_| UNAVAILABLE.into()),
    }
}

fn run(
    mut command: Command,
    bytes: &[u8],
    timeout: Duration,
    active: impl Fn() -> bool,
) -> io::Result<Reply> {
    let deadline = Instant::now() + timeout;
    let (mut client, server) = UnixStream::pair()?;
    client.set_nonblocking(true)?;
    let mut child = command
        .stdin(OwnedFd::from(server.try_clone()?))
        .stdout(OwnedFd::from(server))
        .stderr(Stdio::null())
        .spawn()?;
    drop(command);
    let result = (|| {
        let mut sent = 0;
        let mut answer = Vec::new();
        let mut buffer = [0; 8192];
        while active() && Instant::now() < deadline {
            let progress = if sent < bytes.len() {
                client.write(&bytes[sent..]).and_then(|length| {
                    if length == 0 {
                        return Err(io::ErrorKind::WriteZero.into());
                    }
                    sent += length;
                    if sent == bytes.len() {
                        client.shutdown(Shutdown::Write)?;
                    }
                    Ok(())
                })
            } else {
                match client.read(&mut buffer) {
                    Ok(0) => {
                        if let Some(status) = child.try_wait()? {
                            if !status.success() || answer.last() != Some(&b'\n') {
                                return Err(io::Error::other(UNAVAILABLE));
                            }
                            return Ok(serde_json::from_slice(&answer)?);
                        }
                        Err(io::ErrorKind::WouldBlock.into())
                    }
                    Ok(length) => {
                        if (answer.len() + length) as u64 > 2 * MAX_BACKUP {
                            return Err(io::Error::other(UNAVAILABLE));
                        }
                        answer.extend_from_slice(&buffer[..length]);
                        Ok(())
                    }
                    Err(error) => Err(error),
                }
            };
            match progress {
                Ok(()) => (),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10))
                }
                Err(error) => return Err(error),
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn regular_files_only_including_when_a_fifo_has_no_writer() {
        use rustix::fs::{CWD, Mode, mkfifoat};
        let path = std::env::temp_dir().join(format!("ztnet-test-{}.fifo", std::process::id()));
        mkfifoat(CWD, &path, Mode::RUSR | Mode::WUSR).unwrap();
        let result = regular(&path);
        std::fs::remove_file(path).unwrap();
        assert!(result.is_err());
        assert!(regular(&std::env::current_exe().unwrap()).is_ok());
    }

    #[test]
    fn only_the_current_unexpired_selection_can_be_taken_once() {
        let versioned = r#"{"version":2,"policy":"PRIVATE"}"#;
        let pick = || {
            let value = select(versioned.into(), epoch()).unwrap();
            assert!(!value.to_string().contains("PRIVATE"));
            value["handle"].as_str().unwrap().to_owned()
        };
        let old = pick();
        let fresh = pick();
        assert!(take(&old).is_none());
        assert_eq!(take(&fresh).unwrap().text, versioned);
        assert!(take(&fresh).is_none());
        let lost = pick();
        let reading = epoch();
        cancel();
        assert_eq!(select(versioned.into(), reading).unwrap(), Value::Null);
        assert!(take(&lost).is_none());
        let late = pick();
        SELECTION.lock().unwrap().as_mut().unwrap().expires = Instant::now();
        assert!(take(&late).is_none());
        let legacy = r#"{"version":1}"#;
        assert_eq!(select(legacy.into(), epoch()).unwrap(), legacy);
    }

    #[test]
    fn only_legacy_archives_reach_the_privileged_route() {
        for op in ["preview", "restore"] {
            let permits = |backup: &str| network(&json!({"op": op, "backup": backup})).is_ok();
            assert!(permits(r#"{"version":1,"firewall":{"apps":[]}}"#));
            assert!(!permits(r#"{"version":2}"#));
            assert!(!permits(
                r#"{"version":1,"firewall":{"apps":[],"containers":[]}}"#
            ));
            assert!(!permits(r#"{"version":1,"version":2}"#));
        }
    }

    #[test]
    fn child_requires_a_complete_bounded_reply_and_cancels_promptly() {
        let reply = b"{\"kind\":\"unavailable\",\"message\":\"missing\"}\n";
        let echo = |bytes: &[u8]| run(Command::new("cat"), bytes, TIMEOUT, || true);
        assert!(matches!(echo(reply), Ok(Reply::Unavailable { .. })));
        assert!(echo(&reply[..reply.len() - 1]).is_err());
        assert!(run(Command::new("yes"), reply, TIMEOUT, || true).is_err());
        let sleep = || {
            let mut command = Command::new("sleep");
            command.arg("2");
            command
        };
        for error in [
            run(sleep(), reply, Duration::from_millis(10), || true),
            run(sleep(), reply, TIMEOUT, || false),
        ] {
            assert!(matches!(error, Err(e) if e.kind() == io::ErrorKind::TimedOut));
        }
    }
}
