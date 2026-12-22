//! The local API on `/run/ztnet/firewall.sock`: one JSON request per line, one JSON response
//! per line. The `ztnet firewall` command and the desktop app use it; only root and members of
//! the `ztnet` group can connect and are accepted.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::activity::Entry;
use crate::rules::{AppRule, Rules};

/// Requests larger than this are refused.
pub const MAX_REQUEST: u64 = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Status,
    Rules,
    /// Replaces the whole document.
    Replace {
        rules: Rules,
    },
    /// Turns the firewall on or off; off keeps the rules.
    Switch {
        on: bool,
    },
    /// Adds or replaces one app's rule.
    Put {
        rule: AppRule,
    },
    /// Removes one app's rule, so the app is allowed again.
    Remove {
        app: String,
    },
    /// Keeps a change made from a remote session.
    Confirm,
    Activity,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Response {
    pub fn success(result: impl Serialize) -> Self {
        Self {
            ok: true,
            result: serde_json::to_value(result).ok(),
            error: None,
        }
    }

    pub fn failure(error: impl Into<String>) -> Self {
        Self {
            ok: false,
            result: None,
            error: Some(error.into()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// Whether the member has the firewall on.
    pub on: bool,
    /// Whether the kernel holds ZTNET's table.
    pub enforcing: bool,
    pub apps: usize,
    /// Cgroups the helper has matched to a rule or found to be no app.
    pub cgroups: usize,
    /// Seconds left to confirm a change made from a remote session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changed {
    /// Seconds left to confirm, when the change came from a remote session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<u64>,
}

pub type Activity = Vec<Entry>;

/// Reads one request line, at most `MAX_REQUEST` bytes.
pub fn read_request(stream: &UnixStream) -> io::Result<Request> {
    let mut line = String::new();
    BufReader::new(stream.take(MAX_REQUEST)).read_line(&mut line)?;
    serde_json::from_str(&line).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub fn write_response(mut stream: &UnixStream, response: &Response) -> io::Result<()> {
    let mut line = serde_json::to_vec(response)?;
    line.push(b'\n');
    stream.write_all(&line)
}

/// Sends one request to the helper and returns its result.
pub fn call(socket: &Path, request: &Request) -> Result<Value, String> {
    let stream = UnixStream::connect(socket).map_err(|error| match error.kind() {
        io::ErrorKind::PermissionDenied => {
            format!("cannot reach the firewall helper at {}: only root and the ztnet group may change rules", socket.display())
        }
        _ => format!("cannot reach the firewall helper at {}: {error}", socket.display()),
    })?;
    let mut line = serde_json::to_vec(request).map_err(|error| error.to_string())?;
    line.push(b'\n');
    (&stream)
        .write_all(&line)
        .map_err(|error| error.to_string())?;
    let mut answer = String::new();
    BufReader::new(&stream)
        .read_line(&mut answer)
        .map_err(|error| error.to_string())?;
    let response: Response = serde_json::from_str(&answer)
        .map_err(|_| "the firewall helper closed the connection".to_string())?;
    if response.ok {
        Ok(response.result.unwrap_or(Value::Null))
    } else {
        Err(response
            .error
            .unwrap_or_else(|| "the firewall helper refused the request".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Mode;

    #[test]
    fn requests_round_trip() {
        let request = Request::Put {
            rule: AppRule {
                app: "firefox".into(),
                mode: Mode::Block,
                sites: vec![],
                networks: None,
                skip_exit: false,
            },
        };
        let text = serde_json::to_string(&request).expect("json");
        assert_eq!(
            text,
            r#"{"op":"put","rule":{"app":"firefox","mode":"block"}}"#
        );
        assert_eq!(
            serde_json::from_str::<Request>(&text).expect("request"),
            request
        );
        assert!(serde_json::from_str::<Request>(r#"{"op":"remove","app":"a","x":1}"#).is_err());
    }
}
