//! `ztnet-firewalld desktop`: the desktop app's way to the network (`docs/desktop.md`). systemd
//! starts one for each connection to `/run/ztnet-desktop.sock`, which only root and the `ztnet`
//! group can open. Standard input and output are the connection: one JSON request per line, one
//! JSON response per line. Trusted networks and the connect switch stay with the `ztnet` command,
//! so the app and the command line decide the same way.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::backup::{self, Home, Plan, TrustedFiles};
use crate::control::{MAX_REQUEST, Response};
use crate::tailscaled::{self, local_api};

/// The connection changes kept for Activity.
const CHANGES: usize = 100;

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    State,
    /// The one connect switch; on at a trusted network means Connect Anyway.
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
    },
    Distrust {
        name: String,
    },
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

pub fn run() -> Result<(), String> {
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
            .and_then(handle);
        let response = match result {
            Ok(value) => Response::success(value),
            Err(error) => Response::failure(error),
        };
        let mut answer = serde_json::to_vec(&response).map_err(|error| error.to_string())?;
        answer.push(b'\n');
        output
            .write_all(&answer)
            .and_then(|()| output.flush())
            .map_err(|error| error.to_string())?;
    }
}

fn handle(request: Request) -> Result<Value, String> {
    match request {
        Request::State => state(),
        Request::Connect { on } => ztnet(&[if on { "up" } else { "down" }]),
        Request::Join {
            server,
            token,
            device,
        } => join(&server, &token, &device),
        Request::SignOut => local_api("POST", "logout", None),
        Request::Exit { id } => exit(&id),
        Request::LocalAccess { on } => preference("ExitNodeAllowLANAccess", json!(on)),
        Request::Dns { on } => preference("CorpDNS", json!(on)),
        Request::Rename { device } => {
            preference("Hostname", json!(valid_device(&device)?)).map(|_| Value::Null)
        }
        Request::Ping { address } => ping(address),
        Request::Here => here(),
        Request::Trust { name, any } => {
            // The name is an argument of its own, but must not read as an option.
            if name.starts_with('-') {
                return Err("the name cannot start with a dash".into());
            }
            if any {
                ztnet(&["trusted", "add", &name, "--any-ssid"])
            } else {
                ztnet(&["trusted", "add", &name])
            }
        }
        Request::Distrust { name } => ztnet(&["trusted", "remove", &name]),
        Request::PauseOnTrusted { on } => ztnet(&["trusted", if on { "on" } else { "off" }]),
        Request::AtHome { exit_only } => {
            ztnet(&["trusted", "home", if exit_only { "exit" } else { "pause" }])
        }
        Request::Backup => backup::document().map(Value::String),
        Request::Preview { backup } => {
            let plan = Plan::new(&backup)?;
            Ok(json!({
                "created": plan.created(),
                "changes": plan.changes,
                "skipped": plan.skipped,
            }))
        }
        Request::Restore { backup } => {
            let pending = Plan::new(&backup)?.apply()?;
            ztnet(&["trusted", "check"])?;
            Ok(json!({ "pending": pending }))
        }
    }
}

fn state() -> Result<Value, String> {
    let status = local_api("GET", "status", None)?;
    let preferences = local_api("GET", "prefs", None)?;
    let files = TrustedFiles::new();
    let trusted = files.read()?;
    let memory = backup::read_or_empty(&files.path("trusted-state"))?;
    let remembered = |name: &str| {
        memory
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .unwrap_or_default()
    };
    Ok(json!({
        "network": network(&status, &preferences),
        "trusted": {
            "enabled": trusted.enabled,
            "exit_only": trusted.home == Home::Exit,
            "paused": remembered("paused="),
            "anyway": remembered("anyway="),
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

fn text(value: &Value) -> &str {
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

fn note(event: &str, name: &str) -> Result<(), String> {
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
    if !matches!(backend_state(&status), "NoState" | "NeedsLogin") {
        return Err("this device already belongs to a network".into());
    }
    let mut preferences = local_api("GET", "prefs", None)?;
    preferences["ControlURL"] = json!(server);
    preferences["Hostname"] = json!(valid_device(device)?);
    preferences["WantRunning"] = json!(true);
    preferences["LoggedOut"] = json!(false);
    // On by default (#6, ADR-006), as `ztnet setup` does.
    preferences["ExitNodeAllowLANAccess"] = json!(true);
    let start = json!({ "UpdatePrefs": preferences, "AuthKey": token });
    local_api("POST", "start", Some(&start))?;
    local_api("POST", "login-interactive", None)
}

fn preference(name: &str, value: Value) -> Result<Value, String> {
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

fn here() -> Result<Value, String> {
    let answer = ztnet(&["trusted", "here"])?;
    let mut fields = text(&answer).trim_end_matches('\n').split('\t');
    let mut next = || fields.next().unwrap_or_default().to_string();
    let (ssid, check, pin, trusted) = (next(), next(), next(), next());
    Ok(json!({
        "online": !trusted.is_empty(),
        "ssid": ssid,
        "check": check,
        "passed": !pin.is_empty(),
        "trusted": if trusted == "-" { "" } else { &trusted },
    }))
}

/// Runs the `ztnet` command and returns what it printed.
fn ztnet(arguments: &[&str]) -> Result<Value, String> {
    let program = std::env::var_os("ZTNET_COMMAND").unwrap_or_else(|| "/usr/bin/ztnet".into());
    let output = Command::new(program)
        .args(arguments)
        // Standard input and output are the app's connection.
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cannot run ztnet: {error}"))?;
    if output.status.success() {
        return Ok(Value::String(
            String::from_utf8_lossy(&output.stdout).into_owned(),
        ));
    }
    let error = String::from_utf8_lossy(&output.stderr);
    let last = error.lines().last().unwrap_or("ztnet failed");
    Err(last.strip_prefix("ztnet: ").unwrap_or(last).into())
}

/// tailscaled stays in `NoState` until the server answers. With a key the device belongs to a
/// network all the same and is on its way to it.
fn backend_state(status: &Value) -> &str {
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
