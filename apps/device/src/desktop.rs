//! The desktop app's requests about the network (`docs/desktop.md`): one JSON request, one JSON
//! response. The on/off switch and the trusted networks go through the `Device`, so the app and
//! the command line decide the same way.

use std::fs;
#[cfg(unix)]
use std::io::{self, BufRead, BufReader, Read, Write};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::backup::{self, Home, Plan, TrustedFiles};
#[cfg(unix)]
use crate::control::{self, MAX_REQUEST, Response};
use crate::device::Device;
use crate::tailscaled::{self, local_api};

/// The connection changes kept for Activity.
const CHANGES: usize = 100;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    State,
    /// The on/off switch, which only the member turns. On at a trusted network waits there while
    /// Pause At Home is on.
    Connect {
        on: bool,
    },
    /// Joins a network. Without a token the state gets an address to sign in at.
    Join {
        server: String,
        token: String,
        device: String,
    },
    SignOut,
    /// Uses an exit node by its ID, or none when it is empty.
    Exit {
        id: String,
    },
    LocalAccess {
        on: bool,
    },
    Dns {
        on: bool,
    },
    Rename {
        device: String,
    },
    /// How long an exit node takes to answer, and whether it is reached directly.
    Ping {
        address: std::net::IpAddr,
    },
    /// The network this device is on, with its router check.
    Here,
    Trust {
        name: String,
        /// Accept any Wi-Fi name, or a wired network, with the same router.
        any: bool,
        /// Another device than the router to check, `host:port`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        check: Option<String>,
    },
    Distrust {
        name: String,
    },
    /// Pause At Home.
    PauseOnTrusted {
        on: bool,
    },
    AtHome {
        exit_only: bool,
    },
    Backup,
    /// What restoring a backup would change.
    Preview {
        backup: String,
    },
    Restore {
        backup: String,
    },
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Change {
    at: u64,
    event: String,
    network: String,
}

pub fn handle(request: Request, device: &impl Device) -> Result<Value, String> {
    match request {
        Request::State => state(),
        Request::Connect { on } => device.connect(on).map(|()| Value::Null),
        Request::Join {
            server,
            token,
            device: name,
        } => device.as_member(|| join(&server, &token, &name)),
        Request::SignOut => device.as_member(|| local_api("POST", "logout", None)),
        Request::Exit { id } => {
            exit(&id)?;
            // Where the exit node is off at home, the new one goes off too.
            device.check().map(|()| Value::Null)
        }
        Request::LocalAccess { on } => preference("ExitNodeAllowLANAccess", json!(on)),
        Request::Dns { on } => preference("CorpDNS", json!(on)),
        Request::Rename { device: name } => preference("Hostname", json!(valid_device(&name)?)),
        Request::Ping { address } => ping(address),
        Request::Here => {
            let here = device.here()?;
            Ok(json!({
                "online": here.is_some(),
                "ssid": here.as_ref().map_or("", |here| &here.ssid),
                "check": here.as_ref().map_or("", |here| &here.check),
                "passed": here.as_ref().is_some_and(|here| !here.pin.is_empty()),
                "trusted": here.as_ref().map_or("", |here| &here.trusted),
            }))
        }
        Request::Trust { name, any, check } => device
            .trust(&name, any, check.as_deref())
            .map(|()| Value::Null),
        Request::Distrust { name } => device.distrust(&name).map(|()| Value::Null),
        Request::PauseOnTrusted { on } => device.pause_on_trusted(on).map(|()| Value::Null),
        Request::AtHome { exit_only } => {
            let home = if exit_only { Home::Exit } else { Home::Pause };
            device.at_home(home).map(|()| Value::Null)
        }
        Request::Backup => backup::document(device).map(Value::String),
        Request::Preview { backup } => {
            let plan = Plan::new(&backup, device)?;
            serde_json::to_value(plan.preview).map_err(|error| error.to_string())
        }
        Request::Restore { backup } => {
            let pending = Plan::new(&backup, device)?.apply(device)?;
            device.check()?;
            Ok(json!({ "pending": pending }))
        }
    }
}

/// Answers the desktop app on standard input and output: one JSON request per line, one JSON
/// response per line.
#[cfg(unix)]
pub fn serve(device: &impl Device) -> Result<(), String> {
    let mut input = BufReader::new(io::stdin().lock());
    let mut output = io::stdout().lock();
    loop {
        let mut line = String::new();
        let read = (&mut input)
            .take(MAX_REQUEST)
            .read_line(&mut line)
            .map_err(|error| error.to_string())?;
        if read == 0 {
            return Ok(());
        }
        let result = serde_json::from_str(&line)
            .map_err(|error| format!("unreadable request: {error}"))
            .and_then(|request| handle(request, device));
        let response = match result {
            Ok(value) => Response::success(value),
            Err(error) => Response::failure(error),
        };
        control::write_response(&mut output, &response)
            .and_then(|()| output.flush())
            .map_err(|error| error.to_string())?;
    }
}

fn state() -> Result<Value, String> {
    let status = local_api("GET", "status", None)?;
    let preferences = local_api("GET", "prefs", None)?;
    let files = TrustedFiles::new();
    let trusted = files.read()?;
    let paused = files.paused()?;
    let mut network = network(&status, &preferences);
    if trusted.home == Home::Exit && !paused.is_empty() && network["exit"] == "" {
        // Off at home only: the one that comes back on leaving.
        network["exit"] = json!(text(&preferences["InternalExitNodePrior"]));
    }
    Ok(json!({
        "network": network,
        "trusted": {
            "enabled": trusted.enabled,
            "exit_only": trusted.home == Home::Exit,
            "paused": paused,
            "networks": trusted.networks,
        },
        "changes": changes(&backup::read_or_empty(&files.path("changes"))?),
    }))
}

/// This device only: of the others, just the exit nodes the administrator offers.
fn network(status: &Value, preferences: &Value) -> Value {
    let own = &status["Self"];
    let address = |ipv6: bool| {
        own["TailscaleIPs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .find(|address| address.contains(':') == ipv6)
            .unwrap_or_default()
    };
    let user = &status["User"][own["UserID"].to_string()];
    let mut exits: Vec<Value> = status["Peer"]
        .as_object()
        .into_iter()
        .flat_map(|peers| peers.values())
        .filter(|peer| peer["ExitNodeOption"] == true)
        .map(|peer| {
            json!({
                "id": peer["ID"],
                "name": first_label(&peer["DNSName"]).unwrap_or(text(&peer["HostName"])),
                "online": peer["Online"],
                "address": peer["TailscaleIPs"][0],
                "country": text(&peer["Location"]["Country"]),
                "city": text(&peer["Location"]["City"]),
            })
        })
        .collect();
    exits.sort_by(|one, other| text(&one["name"]).cmp(text(&other["name"])));
    json!({
        "state": backend_state(status),
        "sign_in": text(&status["AuthURL"]),
        "health": status["Health"].as_array().cloned().unwrap_or_default(),
        "server": text(&preferences["ControlURL"]),
        "name": text(&status["CurrentTailnet"]["Name"]),
        "member": text(&user["DisplayName"]),
        "device": match text(&preferences["Hostname"]) {
            "" => text(&own["HostName"]),
            name => name,
        },
        "dns_name": text(&own["DNSName"]).trim_end_matches('.'),
        "ipv4": address(false),
        "ipv6": address(true),
        "offers_exit": own["ExitNodeOption"] == true,
        "local_access": preferences["ExitNodeAllowLANAccess"],
        "dns": preferences["CorpDNS"],
        "exit": text(&preferences["ExitNodeID"]),
        "exits": exits,
    })
}

pub fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn first_label(name: &Value) -> Option<&str> {
    text(name)
        .split('.')
        .next()
        .filter(|label| !label.is_empty())
}

/// The connection changes the `ztnet` command noted, the latest first.
fn changes(list: &str) -> Vec<Change> {
    let mut changes: Vec<Change> = list
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            Some(Change {
                at: fields.next()?.parse().ok()?,
                event: fields.next()?.into(),
                network: fields.next()?.into(),
            })
        })
        .collect();
    changes.reverse();
    changes
}

pub fn note(event: &str, name: &str) -> Result<(), String> {
    let path = TrustedFiles::new().path("changes");
    let list = backup::read_or_empty(&path)?;
    let lines: Vec<&str> = list.lines().collect();
    let kept = &lines[lines.len().saturating_sub(CHANGES - 1)..];
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let mut text = String::new();
    for line in kept {
        text.push_str(line);
        text.push('\n');
    }
    text.push_str(&format!("{now}\t{event}\t{name}\n"));
    let temporary = path.with_extension("app");
    path.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&temporary, text))
        .and_then(|()| fs::rename(&temporary, &path))
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn valid_device(name: &str) -> Result<&str, String> {
    let label = !name.is_empty()
        && name.len() <= 63
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    if label {
        Ok(name)
    } else {
        Err("a device name has letters, digits and dashes, 63 at most".into())
    }
}

/// The same steps as `tailscale up`, without its wait for the network: the app shows the state.
fn join(server: &str, token: &str, device: &str) -> Result<Value, String> {
    let host = server
        .strip_prefix("https://")
        .or_else(|| server.strip_prefix("http://"));
    if host.is_none_or(str::is_empty) || server.contains(char::is_whitespace) {
        return Err("the server address must start with https:// or http://".into());
    }
    let status = local_api("GET", "status", None)?;
    let mut preferences = local_api("GET", "prefs", None)?;
    if !matches!(backend_state(&status), "NoState" | "NeedsLogin") {
        // On Windows a network belongs to whoever joined it, and shows only while they use it.
        if cfg!(windows) && text(&preferences["ControlURL"]) == server {
            return stay_connected();
        }
        return Err("this device already belongs to a network".into());
    }
    preferences["ControlURL"] = json!(server);
    preferences["Hostname"] = json!(valid_device(device)?);
    preferences["WantRunning"] = json!(true);
    preferences["LoggedOut"] = json!(false);
    // On by default (#6, ADR-006), as `ztnet setup` does.
    preferences["ExitNodeAllowLANAccess"] = json!(true);
    preferences["ForceDaemon"] = json!(cfg!(windows));
    let start = json!({ "UpdatePrefs": preferences, "AuthKey": token });
    local_api("POST", "start", Some(&start))?;
    local_api("POST", "login-interactive", None)
}

/// Connects. On Windows the network then also stays on without a window or a signed-in person.
pub fn stay_connected() -> Result<Value, String> {
    let change = json!({
        "WantRunning": true,
        "WantRunningSet": true,
        "ForceDaemon": cfg!(windows),
        "ForceDaemonSet": cfg!(windows),
    });
    local_api("PATCH", "prefs", Some(&change)).map(|_| Value::Null)
}

pub fn preference(name: &str, value: Value) -> Result<Value, String> {
    let mut change = json!({});
    change[name] = value;
    change[format!("{name}Set")] = json!(true);
    local_api("PATCH", "prefs", Some(&change)).map(|_| Value::Null)
}

fn exit(id: &str) -> Result<Value, String> {
    let status = local_api("GET", "status", None)?;
    let state = network(&status, &Value::Null);
    let name = if id.is_empty() {
        ""
    } else {
        state["exits"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|exit| exit["id"] == id)
            .map(|exit| text(&exit["name"]))
            .ok_or("this network has no such exit node")?
    };
    let change = json!({
        "ExitNodeID": id,
        "ExitNodeIDSet": true,
        "ExitNodeIP": "",
        "ExitNodeIPSet": true,
        "AutoExitNode": "",
        "AutoExitNodeSet": true,
    });
    local_api("PATCH", "prefs", Some(&change))?;
    let _lock = backup::lock()?;
    note("exit", name)?;
    Ok(Value::Null)
}

fn ping(address: std::net::IpAddr) -> Result<Value, String> {
    // tailscaled waits for an answer without end, and the first try can get lost on a new path.
    let endpoint = format!("ping?ip={address}&type=disco");
    let result = (0..3)
        .find_map(|_| tailscaled::request("POST", &endpoint, None, Duration::from_secs(2)).ok())
        .ok_or("the exit node does not answer")?;
    if !text(&result["Err"]).is_empty() {
        return Err(text(&result["Err"]).into());
    }
    let seconds = result["LatencySeconds"].as_f64().unwrap_or_default();
    Ok(json!({
        "milliseconds": seconds * 1000.0,
        "direct": !text(&result["Endpoint"]).is_empty(),
    }))
}

/// tailscaled stays in `NoState` until the server answers. With a key the device belongs to a
/// network all the same and is on its way to it.
pub fn backend_state(status: &Value) -> &str {
    match text(&status["BackendState"]) {
        "NoState" if status["HaveNodeKey"] == true => "Starting",
        state => state,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status() -> Value {
        json!({
            "BackendState": "Running",
            "AuthURL": "",
            "Self": {
                "HostName": "laptop",
                "DNSName": "laptop.lab.example.",
                "TailscaleIPs": ["100.64.0.12", "fd7a:115c:a1e0::c"],
                "UserID": 7,
            },
            "User": { "7": { "DisplayName": "Sam" } },
            "CurrentTailnet": { "Name": "lab.example" },
            "Peer": {
                "a": { "ID": "n1", "DNSName": "printer.lab.example.", "TailscaleIPs": ["100.64.0.2"] },
                "b": {
                    "ID": "n2",
                    "DNSName": "gateway.lab.example.",
                    "TailscaleIPs": ["100.64.0.1"],
                    "ExitNodeOption": true,
                    "Online": true,
                },
            },
        })
    }

    #[test]
    fn a_device_with_a_key_is_connecting_while_the_server_is_out_of_reach() {
        let mut status = json!({ "BackendState": "NoState" });
        assert_eq!(backend_state(&status), "NoState");
        status["HaveNodeKey"] = json!(true);
        assert_eq!(backend_state(&status), "Starting");
    }

    #[test]
    fn shows_only_this_device_and_its_exit_nodes() {
        let state = network(
            &status(),
            &json!({ "Hostname": "", "CorpDNS": true, "ControlURL": "https://vpn.example" }),
        );
        assert_eq!(state["ipv4"], "100.64.0.12");
        assert_eq!(state["ipv6"], "fd7a:115c:a1e0::c");
        assert_eq!(state["dns_name"], "laptop.lab.example");
        assert_eq!(state["member"], "Sam");
        assert_eq!(state["device"], "laptop");
        assert_eq!(state["exits"].as_array().map(Vec::len), Some(1));
        assert_eq!(state["exits"][0]["name"], "gateway");
        assert!(!state.to_string().contains("printer"));
    }

    #[test]
    fn lists_changes_latest_first() {
        let list = changes("5\tpaused\tHome\nnot a change\n9\tresumed\tHome\n");
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].at, list[0].event.as_str()), (9, "resumed"));
        assert_eq!(list[1].network, "Home");
    }

    #[test]
    fn checks_device_names() {
        assert!(valid_device("sams-laptop").is_ok());
        for name in ["", "-a", "a-", "a b", "a.b", &"a".repeat(64)] {
            assert!(valid_device(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn refuses_unknown_requests() {
        assert!(serde_json::from_str::<Request>(r#"{"op":"run","command":"id"}"#).is_err());
        assert_eq!(
            serde_json::from_str::<Request>(r#"{"op":"connect","on":true}"#).expect("request"),
            Request::Connect { on: true }
        );
    }
}
