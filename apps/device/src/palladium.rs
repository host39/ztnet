//! Connection to the optional Palladium service on Linux. The socket enforces its own group.

use std::collections::HashSet;
use std::ffi::CString;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use nix::errno::Errno;
use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
use nix::unistd::{Group, Uid, User, getgrouplist};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::backup::{FirewallBackup, read_firewall_rules};
use crate::control::{MAX_REQUEST, Request, Response};
use crate::device::FirewallRulesUse;
use crate::rules::{AppRule, Mode, Rules};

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
    request_at(Path::new(SOCKET), request)
}

fn request_at(path: &Path, request: &Request) -> Result<Option<Value>, String> {
    let Some(answer) = send(path, request)? else {
        return Ok(None);
    };
    let reply: Response = serde_json::from_slice(&answer).map_err(|error| error.to_string())?;
    if reply.ok {
        Ok(Some(reply.result.unwrap_or(Value::Null)))
    } else {
        Err(reply
            .error
            .unwrap_or_else(|| "Palladium refused the request.".into()))
    }
}

pub fn backup_rules(usage: FirewallRulesUse) -> Result<Option<FirewallBackup>, String> {
    let path = Path::new(SOCKET);
    let inquiry = json!({"op": "capabilities", "version": 2});
    let Some(answer) = send(path, &inquiry)? else {
        return Ok(None);
    };
    let reply: BackupReply<BackupCapabilities> = serde_json::from_slice(&answer)
        .map_err(|_| "Palladium returned an invalid capabilities reply.")?;
    if let (false, None, Some(BackupError::Legacy(message))) =
        (&reply.ok, &reply.result, &reply.error)
        && message.starts_with("unreadable request: unknown variant `capabilities`, expected ")
    {
        return request_at(path, &Request::Rules)?
            .ok_or_else(|| "Palladium stopped before exporting the firewall rules.".to_string())
            .and_then(|value| {
                read_firewall_rules(value)
                    .map(FirewallBackup::Legacy)
                    .map(Some)
                    .map_err(|error| format!("cannot read the current firewall rules: {error}"))
            });
    }

    let capabilities: BackupCapabilities = reply.read("capabilities")?;
    if capabilities.version != 2
        || !capabilities.operations.iter().any(|op| op == "export")
        || !["policy.read", "destinations.read"].iter().all(|grant| {
            capabilities
                .permissions
                .iter()
                .any(|permission| permission == grant)
        })
    {
        return Err("Palladium did not authorize rules export for this session.".into());
    }
    let answer = versioned_reply(path, &json!({"op": "export", "version": 2}), "rules export")?;
    let export: RulesExport = decode_reply(&answer, "rules export")?;
    // The typed decoder rejects duplicated and unknown fields. Keep the
    // validated wire document so the archive preserves every explicit field.
    let wire: Value = decode_reply(&answer, "rules export")?;
    export.validate(&wire)?;
    if !export.is_legacy() {
        return match usage {
            FirewallRulesUse::Backup => Ok(Some(FirewallBackup::Versioned(wire))),
            _ => Err("The current Palladium policy requires a versioned confirmation session to restore.".into()),
        };
    }
    let rules = Rules {
        apps: export.policy.apps,
    };
    match usage {
        FirewallRulesUse::Backup => (),
        FirewallRulesUse::Restore => {
            return Err(
                "Restoring firewall rules to this Palladium service requires a versioned confirmation session."
                    .into(),
            );
        }
        FirewallRulesUse::Preview(wanted) => validate_preview(path, &capabilities, &wanted)?,
    }
    Ok(Some(FirewallBackup::Legacy(rules)))
}

fn validate_preview(
    path: &Path,
    capabilities: &BackupCapabilities,
    rules: &Rules,
) -> Result<(), String> {
    if !capabilities
        .operations
        .iter()
        .any(|op| op == "validate_replace")
        || !capabilities
            .permissions
            .iter()
            .any(|grant| grant == "policy.manage")
    {
        return Err("Palladium did not authorize restore preview for this session.".into());
    }
    let revision = capabilities.revisions["rules_revision"]
        .as_str()
        .filter(|revision| !revision.is_empty())
        .ok_or("Palladium returned no rules revision for restore preview.")?;
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Validation {
        can_activate: bool,
    }

    let validation: Validation = versioned_read(
        path,
        &json!({
            "version": 2,
            "op": "validate_replace",
            "expected_revision": revision,
            "backup": { "version": 1, "rules": rules },
        }),
        "restore preview",
    )?;
    if !validation.can_activate {
        return Err("Palladium did not validate the proposed firewall rules.".into());
    }
    Ok(())
}

fn versioned_read<T: serde::de::DeserializeOwned>(
    path: &Path,
    request: &Value,
    operation: &str,
) -> Result<T, String> {
    decode_reply(&versioned_reply(path, request, operation)?, operation)
}

fn versioned_reply(path: &Path, request: &Value, operation: &str) -> Result<Vec<u8>, String> {
    send(path, request)?.ok_or_else(|| format!("Palladium stopped before completing {operation}."))
}

fn decode_reply<T: serde::de::DeserializeOwned>(
    answer: &[u8],
    operation: &str,
) -> Result<T, String> {
    let reply: BackupReply<T> = serde_json::from_slice(answer)
        .map_err(|_| format!("Palladium returned invalid {operation} data."))?;
    reply.read(operation)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BackupReply<T> {
    ok: bool,
    result: Option<T>,
    error: Option<BackupError>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum BackupError {
    Legacy(String),
    Versioned { code: String, message: String },
}

impl<T> BackupReply<T> {
    fn read(self, operation: &str) -> Result<T, String> {
        match (self.ok, self.result, self.error) {
            (true, Some(result), None) => Ok(result),
            (false, None, Some(BackupError::Versioned { code, message })) => {
                Err(format!("Palladium refused {operation} ({code}): {message}"))
            }
            _ => Err(format!("Palladium returned an invalid {operation} reply.")),
        }
    }
}

#[derive(Deserialize)]
struct BackupCapabilities {
    version: u64,
    operations: Vec<String>,
    permissions: Vec<String>,
    #[serde(default)]
    revisions: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RulesExport {
    version: u64,
    policy: ExportedPolicy,
    containers: Vec<ContainerRule>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportedPolicy {
    #[serde(default = "legacy_policy_version")]
    version: u64,
    apps: Vec<AppRule>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContainerRule {
    id: String,
    #[serde(rename = "rule")]
    _rule: ContainerPolicy,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContainerPolicy {
    #[serde(rename = "mode")]
    _mode: Mode,
    #[serde(default, rename = "sites")]
    _sites: Vec<String>,
}

fn legacy_policy_version() -> u64 {
    1
}

impl RulesExport {
    pub(crate) fn is_legacy(&self) -> bool {
        self.policy.version == legacy_policy_version() && self.containers.is_empty()
    }

    pub(crate) fn validate(&self, wire: &Value) -> Result<(), String> {
        // Serde also accepts positional arrays for structs. The wire format
        // defines objects, including inside the lists.
        if !wire.is_object()
            || !wire["policy"].is_object()
            || !wire["policy"]["apps"].as_array().is_some_and(|apps| {
                apps.iter().all(|app| {
                    app.is_object() && (app["networks"].is_null() || app["networks"].is_object())
                })
            })
            || !wire["containers"].as_array().is_some_and(|rows| {
                rows.iter()
                    .all(|row| row.is_object() && row["rule"].is_object())
            })
        {
            return Err("invalid rules export data".into());
        }
        if self.version != 2 || !matches!(self.policy.version, 1 | 2) {
            return Err("unsupported Palladium rules export version".into());
        }

        // Palladium owns the semantics of the versioned export. Apply the
        // local validator only when projecting to the legacy format.
        if self.is_legacy() {
            Rules {
                apps: self.policy.apps.clone(),
            }
            .validate()
            .map_err(|error| error.to_string())?;
        }

        let mut ids = HashSet::new();
        for row in &self.containers {
            if row.id.is_empty() || row.id.chars().any(char::is_control) || !ids.insert(&row.id) {
                return Err("invalid or unsupported saved Palladium container rule".into());
            }
        }
        Ok(())
    }
}

fn send(path: &Path, request: &impl Serialize) -> Result<Option<Vec<u8>>, String> {
    connect(path)?
        .map(|stream| exchange(stream, request))
        .transpose()
}

fn exchange(mut stream: UnixStream, request: &impl Serialize) -> Result<Vec<u8>, String> {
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
    Ok(answer)
}
