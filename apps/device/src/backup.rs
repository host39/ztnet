//! `ztnet backup` and `ztnet restore` (#52, `docs/backup.md`): the device's ZTNET configuration in
//! one file on the device. Firewall rules go through the helper's local API, network settings
//! through tailscaled's, and the trusted networks are the files of the `ztnet` command. The file
//! holds no key, token or sign-in state.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::cli::{complain, say, timestamp};
use crate::control::{Changed, Damage, Request, Status};
use crate::device::{Device, FirewallRulesUse};
use crate::platform::{self, PLATFORM};
use crate::rules::{AppRule, Mode, Rules};
use crate::tailscaled::local_api;

const FORMAT: &str = "ztnet-backup";
const VERSION: u64 = 1;
#[cfg(target_os = "linux")]
const VERSIONED_FIREWALL_BACKUP: u64 = 2;
const MAX_SIZE: u64 = 1 << 20;
/// What an empty control server address means to tailscaled.
const HOSTED: &str = "https://controlplane.tailscale.com";
const AUTO_EXIT: &str = "auto:any";

const USAGE: &str = "\
Usage: ztnet backup <file|->
       ztnet restore [--yes] <file|->

`backup` writes this device's firewall rules, trusted networks and network settings to a new
file. It holds no keys and no sign-in, but it names your apps, sites and Wi-Fi networks.
`restore` shows what will change, asks, and replaces the current configuration; --yes does not
ask. After a reinstall sign in first (`ztnet setup`), then restore.";

/// The backup file; Android reads and writes the same format for its own platform.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Backup<F = Rules> {
    format: String,
    version: u64,
    platform: String,
    created: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    firewall: Option<F>,
    trusted: Trusted,
    network: Network,
}

#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum FirewallBackup {
    Legacy(Rules),
    #[cfg(target_os = "linux")]
    Versioned(Value),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trusted {
    pub enabled: bool,
    pub home: Home,
    pub networks: Vec<TrustedNetwork>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Home {
    Pause,
    Exit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrustedNetwork {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ssid: String,
    pub check: String,
    pub pin: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Network {
    control_url: String,
    /// The exit node's full tailnet name, `auto:any`, or empty without one.
    exit_node: String,
    exit_node_lan_access: bool,
    accept_dns: bool,
    accept_routes: bool,
}

/// Reads a backup made on this platform and checks all of it.
fn parse(text: &str) -> Result<Backup, String> {
    let value: Value = serde_json::from_str(text).map_err(|error| format!("not JSON: {error}"))?;
    if value["format"] != FORMAT {
        return Err("not a ZTNET backup".into());
    }
    #[cfg(target_os = "linux")]
    if value["version"] == VERSIONED_FIREWALL_BACKUP {
        return refuse_versioned_restore(text, &value);
    }
    if value["version"] != VERSION {
        return Err(format!("unknown format version {}", value["version"]));
    }
    if value["platform"] != PLATFORM {
        return Err(format!("made on {}, not {PLATFORM}", value["platform"]));
    }
    if !cfg!(target_os = "linux") || value.get("firewall").is_some() {
        require_firewall_apps(&value["firewall"])?;
    }
    let backup: Backup = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if let Some(rules) = &backup.firewall {
        rules.validate().map_err(|error| error.to_string())?;
    }
    backup.validate_settings()?;
    Ok(backup)
}

impl<F> Backup<F> {
    fn validate_settings(&self) -> Result<(), String> {
        if self.created.chars().any(char::is_control) {
            return Err("its date is not allowed".into());
        }
        self.trusted.validate()?;
        self.network.validate()
    }
}

#[cfg(target_os = "linux")]
fn refuse_versioned_restore(text: &str, value: &Value) -> Result<Backup, String> {
    if value["platform"] != PLATFORM {
        return Err(format!("made on {}, not {PLATFORM}", value["platform"]));
    }
    let backup: Backup<crate::palladium::RulesExport> =
        serde_json::from_str(text).map_err(|error| error.to_string())?;
    let firewall = backup
        .firewall
        .as_ref()
        .ok_or("it has no versioned firewall policy")?;
    firewall.validate(&value["firewall"])?;
    if firewall.is_legacy() {
        return Err("format version 2 requires versioned firewall policy".into());
    }
    backup.validate_settings()?;
    Err("this backup contains versioned Palladium policy and restoring it requires a versioned confirmation session unavailable in this version of ZTNET".into())
}

fn require_firewall_apps(rules: &Value) -> Result<(), String> {
    // Rules defaults a missing apps field to empty, which a restore uses to clear the rules.
    if !rules["apps"].is_array() {
        return Err("it has no list of firewall rules".into());
    }
    Ok(())
}

impl Trusted {
    fn validate(&self) -> Result<(), String> {
        let mut seen = HashSet::new();
        for network in &self.networks {
            let name = &network.name;
            if name.is_empty() || name == "-" || name.chars().any(char::is_control) {
                return Err(format!("network name {name:?} is not allowed"));
            }
            if !seen.insert(name) {
                return Err(format!("network {name:?} is listed twice"));
            }
            if network.ssid.chars().any(char::is_control) {
                return Err(format!("network {name:?}: the Wi-Fi name is not allowed"));
            }
            if !valid_check(&network.check) {
                return Err(format!(
                    "network {name:?}: the router check must be host:port"
                ));
            }
            if !valid_pin(&network.pin) {
                return Err(format!(
                    "network {name:?}: the pin must be sha256//<base64 of 32 bytes>"
                ));
            }
        }
        Ok(())
    }
}

pub fn valid_check(check: &str) -> bool {
    let Some((host, port)) = check.rsplit_once(':') else {
        return false;
    };
    let host = match host.strip_prefix('[') {
        Some(rest) => rest
            .strip_suffix(']')
            .is_some_and(|address| address.parse::<std::net::Ipv6Addr>().is_ok()),
        None => {
            !host.is_empty()
                && host
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
        }
    };
    host && port.bytes().all(|byte| byte.is_ascii_digit())
        && port.parse::<u16>().is_ok_and(|port| port > 0)
}

/// 32 bytes are 43 characters of base64 and one `=`.
fn valid_pin(pin: &str) -> bool {
    pin.strip_prefix("sha256//")
        .and_then(|encoded| encoded.strip_suffix('='))
        .is_some_and(|encoded| {
            encoded.len() == 43
                && encoded
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/'))
        })
}

impl Network {
    fn validate(&self) -> Result<(), String> {
        let host = self
            .control_url
            .strip_prefix("https://")
            .or_else(|| self.control_url.strip_prefix("http://"));
        if host.is_none_or(str::is_empty)
            || self.control_url.contains(|character: char| {
                character.is_whitespace() || character.is_control() || character == '@'
            })
        {
            return Err("the control server must be an http(s) URL".into());
        }
        if self
            .exit_node
            .contains(|character: char| character.is_whitespace() || character.is_control())
        {
            return Err("the exit node is not a device name".into());
        }
        Ok(())
    }
}

/// In the trusted network files: what is paused.
pub const PAUSED: &str = "trusted-state";
/// Changes with each press of the on/off switch, so that what began before it gives way.
#[cfg(any(windows, target_os = "macos"))]
pub const SWITCHED: &str = "switched";

/// The trusted network files, on Linux those of the `ztnet` command (`apps/linux/ztnet`).
pub struct TrustedFiles {
    directory: PathBuf,
}

impl TrustedFiles {
    pub fn new() -> Self {
        Self {
            directory: platform::state_directory(),
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.directory.join(name)
    }

    pub fn read(&self) -> Result<Trusted, String> {
        let list = read_or_empty(&self.path("trusted-networks"))?;
        let networks = list
            .lines()
            .filter_map(|line| {
                let mut fields = line.split('\t').map(ToString::to_string);
                Some(TrustedNetwork {
                    name: fields.next().filter(|name| !name.is_empty())?,
                    ssid: fields.next()?,
                    check: fields.next()?,
                    pin: fields.next()?,
                })
            })
            .collect();
        Ok(Trusted {
            enabled: !self.path("trusted-off").exists(),
            home: if self.path("trusted-exit-only").exists() {
                Home::Exit
            } else {
                Home::Pause
            },
            networks,
        })
    }

    pub fn write(&self, trusted: &Trusted) -> Result<(), String> {
        let mut list = String::new();
        for network in &trusted.networks {
            let fields = [&network.name, &network.ssid, &network.check, &network.pin];
            list.push_str(&fields.map(String::as_str).join("\t"));
            list.push('\n');
        }
        let path = self.path("trusted-networks");
        let temporary = self.path("trusted-networks.tmp");
        fs::create_dir_all(&self.directory)
            .and_then(|()| fs::write(&temporary, list))
            .and_then(|()| fs::rename(&temporary, &path))
            .and_then(|()| mark(&self.path("trusted-off"), !trusted.enabled))
            .and_then(|()| mark(&self.path("trusted-exit-only"), trusted.home == Home::Exit))
            .map_err(|error| format!("cannot save the trusted networks: {error}"))
    }

    /// The trusted network this device is paused on, or empty.
    pub fn paused(&self) -> Result<String, String> {
        let state = read_or_empty(&self.path(PAUSED))?;
        let name = state.lines().find_map(|line| line.strip_prefix("paused="));
        Ok(name.unwrap_or_default().into())
    }
}

pub fn read_or_empty(path: &Path) -> Result<String, String> {
    match fs::read_to_string(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        other => other.map_err(|error| format!("{}: {error}", path.display())),
    }
}

/// A setting that is on while its file exists.
fn mark(path: &Path, on: bool) -> io::Result<()> {
    if on {
        return fs::write(path, "");
    }
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// tailscaled's settings and the devices it knows.
struct Tailscaled {
    preferences: Value,
    status: Value,
}

impl Tailscaled {
    fn read() -> Result<Self, String> {
        Ok(Self {
            preferences: local_api("GET", "prefs", None)?,
            status: local_api("GET", "status", None)?,
        })
    }

    fn text(&self, name: &str) -> &str {
        self.preferences[name].as_str().unwrap_or_default()
    }

    fn flag(&self, name: &str) -> bool {
        self.preferences[name].as_bool().unwrap_or_default()
    }

    fn signed_in(&self) -> bool {
        !matches!(
            self.status["BackendState"].as_str(),
            None | Some("NoState" | "NeedsLogin")
        )
    }

    fn peers(&self) -> impl Iterator<Item = &Value> {
        self.status["Peer"]
            .as_object()
            .into_iter()
            .flat_map(|peers| peers.values())
    }

    /// `exit_paused`: the exit node is off only because this is a trusted network, so the one
    /// that comes back on leaving counts.
    fn network(&self, exit_paused: bool) -> Network {
        let chosen = match self.text("ExitNodeID") {
            "" if exit_paused => self.text("InternalExitNodePrior"),
            id => id,
        };
        let exit_node = if self.text("AutoExitNode").is_empty() {
            self.peers()
                .find(|peer| !chosen.is_empty() && peer["ID"] == chosen)
                .map(device_name)
                .unwrap_or_default()
        } else {
            AUTO_EXIT.into()
        };
        let control_url = match self.text("ControlURL") {
            "" => HOSTED,
            url => url,
        };
        Network {
            control_url: control_url.into(),
            exit_node,
            exit_node_lan_access: self.flag("ExitNodeAllowLANAccess"),
            accept_dns: self.flag("CorpDNS"),
            accept_routes: self.flag("RouteAll"),
        }
    }

    /// The change to tailscaled's settings, and what it has to leave out.
    fn change(&self, wanted: &Network, now: &Network) -> (Value, Vec<String>) {
        let mut skipped = Vec::new();
        let mut change = json!({
            "ExitNodeAllowLANAccess": wanted.exit_node_lan_access,
            "ExitNodeAllowLANAccessSet": true,
            "CorpDNS": wanted.accept_dns,
            "CorpDNSSet": true,
            "RouteAll": wanted.accept_routes,
            "RouteAllSet": true,
        });
        if wanted.control_url != now.control_url {
            if self.signed_in() {
                skipped.push(format!(
                    "the control server {}: this device is signed in to {}",
                    wanted.control_url, now.control_url
                ));
            } else {
                change["ControlURL"] = json!(wanted.control_url);
                change["ControlURLSet"] = json!(true);
            }
        }
        let exit = if wanted.exit_node.is_empty() {
            Some(("", ""))
        } else if wanted.exit_node == AUTO_EXIT {
            Some(("", "any"))
        } else {
            self.peers()
                .find(|peer| {
                    peer["ExitNodeOption"] == true && device_name(peer) == wanted.exit_node
                })
                .and_then(|peer| peer["ID"].as_str())
                .map(|id| (id, ""))
        };
        match exit {
            Some(_) if wanted.exit_node == now.exit_node => {}
            Some((id, automatic)) => {
                change["ExitNodeID"] = json!(id);
                change["ExitNodeIDSet"] = json!(true);
                change["ExitNodeIP"] = json!("");
                change["ExitNodeIPSet"] = json!(true);
                change["AutoExitNode"] = json!(automatic);
                change["AutoExitNodeSet"] = json!(true);
            }
            None => skipped.push(format!(
                "the exit node {}: this network has no such exit node",
                wanted.exit_node
            )),
        }
        (change, skipped)
    }
}

fn device_name(peer: &Value) -> String {
    let name = peer["DNSName"].as_str().unwrap_or_default();
    name.trim_end_matches('.').into()
}

/// Held while the trusted networks, what is paused or the list of changes is written.
pub fn lock() -> Result<File, String> {
    let path = platform::lock_file();
    private(&path)
        .and_then(|file| file.lock().map(|()| file))
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// Only root may open the lock on Linux: whoever can open it can hold it for ever.
fn private(path: &Path) -> io::Result<File> {
    let file = File::create(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Also for a file that exists already; `/run` keeps it until the next restart.
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

fn firewall_rules(device: &impl Device, usage: FirewallRulesUse) -> Result<Option<Rules>, String> {
    match device.backup_firewall_rules(usage)? {
        None => Ok(None),
        Some(FirewallBackup::Legacy(rules)) => Ok(Some(rules)),
        #[cfg(target_os = "linux")]
        Some(FirewallBackup::Versioned(_)) => Err(
            "Restoring firewall rules to this Palladium service requires a versioned confirmation session.".into(),
        ),
    }
}

pub(crate) fn read_firewall_rules(value: Value) -> Result<Rules, String> {
    require_firewall_apps(&value)?;
    let rules: Rules = serde_json::from_value(value).map_err(|error| error.to_string())?;
    rules.validate().map_err(|error| error.to_string())?;
    Ok(rules)
}

/// A backup of rules that could not be read would hold none, and restoring it would remove them
/// all.
fn refuse_lost(device: &impl Device) -> Result<(), String> {
    let status: Status = serde_json::from_value(device.firewall(Request::Status)?)
        .map_err(|error| error.to_string())?;
    if status.damaged == Some(Damage::Lost) {
        return Err(
            "the firewall rules cannot be read; save a rule or restore a backup first".into(),
        );
    }
    Ok(())
}

/// Returns the seconds left to confirm a change from a remote session.
fn replace_firewall(rules: &Rules, device: &impl Device) -> Result<Option<u64>, String> {
    let request = Request::Replace {
        rules: rules.clone(),
    };
    let changed: Changed =
        serde_json::from_value(device.firewall(request)?).map_err(|error| error.to_string())?;
    Ok(changed.pending)
}

fn current<F>(
    files: &TrustedFiles,
    tailscaled: &Tailscaled,
    firewall: Option<F>,
) -> Result<Backup<F>, String> {
    let trusted = files.read()?;
    let exit_paused = trusted.home == Home::Exit && !files.paused()?.is_empty();
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    Ok(Backup {
        format: FORMAT.into(),
        version: VERSION,
        platform: PLATFORM.into(),
        created: timestamp(seconds),
        firewall,
        network: tailscaled.network(exit_paused),
        trusted,
    })
}

/// `ztnet backup` and `ztnet restore`. `prepare` checks a backup and returns what restoring it
/// does, and the restore itself, with the seconds left to confirm the firewall rules.
pub fn run<Apply: FnOnce() -> Result<Option<u64>, String>>(
    arguments: &[String],
    document: impl FnOnce() -> Result<String, String>,
    prepare: impl FnOnce(&str) -> Result<(Preview, Apply), String>,
) -> Result<(), String> {
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let (source, yes) = match words.as_slice() {
        ["backup", target] => return save(target, &document()?),
        ["restore", "--yes", source] | ["restore", source, "--yes"] => (*source, true),
        ["restore", source] => (*source, false),
        _ => return Err(format!("unknown command\n\n{USAGE}")),
    };
    let (preview, apply) =
        prepare(&read_source(source)?).map_err(|error| format!("{source}: {error}"))?;
    restore(source, yes, &preview, apply)
}

/// This device's configuration as the text of a backup file.
pub fn document(device: &impl Device) -> Result<String, String> {
    let _lock = lock()?;
    let backup = current(
        &TrustedFiles::new(),
        &Tailscaled::read()?,
        device.backup_firewall_rules(FirewallRulesUse::Backup)?,
    )?;
    #[cfg(target_os = "linux")]
    let backup = if matches!(backup.firewall, Some(FirewallBackup::Versioned(_))) {
        Backup {
            version: VERSIONED_FIREWALL_BACKUP,
            ..backup
        }
    } else {
        backup
    };
    if backup.firewall.is_some() {
        refuse_lost(device)?;
    }
    let text = serde_json::to_string_pretty(&backup).map_err(|error| error.to_string())?;
    #[cfg(target_os = "linux")]
    if backup.version == VERSIONED_FIREWALL_BACKUP && text.len() as u64 >= MAX_SIZE {
        // The file writer includes a trailing newline.
        return Err("the versioned backup exceeds the 1 MiB archive size limit".into());
    }
    Ok(text)
}

fn save(target: &str, text: &str) -> Result<(), String> {
    if target == "-" {
        say(text);
        return Ok(());
    }
    platform::create_private(target)
        .and_then(|mut file| writeln!(file, "{text}").and_then(|()| file.sync_all()))
        .map_err(|error| format!("{target}: {error}"))?;
    say(&format!(
        "Saved to {target}. It holds no keys, but it names your apps, sites and Wi-Fi networks."
    ));
    Ok(())
}

fn read_source(source: &str) -> Result<String, String> {
    let mut text = String::new();
    let read = if source == "-" {
        io::stdin().take(MAX_SIZE).read_to_string(&mut text)
    } else {
        File::open(source).and_then(|file| file.take(MAX_SIZE).read_to_string(&mut text))
    };
    read.map(|_| text)
        .map_err(|error| format!("{source}: {error}"))
}

#[cfg(target_os = "linux")]
pub fn preview(source: &str, device: &impl Device) -> Result<(), String> {
    let text = read_source(source)?;
    let wanted =
        parse(&text).map_err(|error| format!("{source}: it cannot be restored: {error}"))?;
    let usage = wanted
        .firewall
        .clone()
        .map_or(FirewallRulesUse::Restore, FirewallRulesUse::Preview);
    let plan = Plan::prepare(wanted, device, usage)?;
    show_preview(&plan.preview, "The saved settings match the backup.");
    Ok(())
}

/// What restoring a backup changes on this device, checked but not done yet.
pub struct Plan {
    wanted: Backup,
    now: Backup,
    settings: Value,
    pub preview: Preview,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Preview {
    created: String,
    /// One line for each difference, now and in the backup.
    changes: Vec<String>,
    /// What this device or network cannot take.
    skipped: Vec<String>,
}

impl Plan {
    pub fn new(text: &str, device: &impl Device) -> Result<Self, String> {
        let wanted = parse(text).map_err(|error| format!("it cannot be restored: {error}"))?;
        Self::prepare(wanted, device, FirewallRulesUse::Restore)
    }

    fn prepare(
        wanted: Backup,
        device: &impl Device,
        usage: FirewallRulesUse,
    ) -> Result<Self, String> {
        let files = TrustedFiles::new();
        let tailscaled = Tailscaled::read()?;
        let firewall = if wanted.firewall.is_some() {
            firewall_rules(device, usage)?
        } else {
            None
        };
        let now = current(&files, &tailscaled, firewall)?;
        let home = |backup: &Backup| backup.trusted.home;
        let exit_changes =
            home(&now) == Home::Exit && wanted.network.exit_node != now.network.exit_node;
        if !files.paused()?.is_empty() && (home(&wanted) != home(&now) || exit_changes) {
            return Err("the backup changes what is paused right now; restore it after leaving the trusted network, or after turning Pause At Home off".into());
        }
        let (settings, mut skipped) = tailscaled.change(&wanted.network, &now.network);
        if wanted.firewall.is_some() && now.firewall.is_none() {
            skipped.push("Firewall rules: Palladium is unavailable to this session.".into());
        }
        Ok(Self {
            preview: Preview {
                created: wanted.created.clone(),
                changes: differences(&now, &wanted),
                skipped,
            },
            wanted,
            now,
            settings,
        })
    }

    /// Returns the seconds left to confirm the firewall rules, from a remote session.
    pub fn apply(&self, device: &impl Device) -> Result<Option<u64>, String> {
        let (wanted, now) = (&self.wanted, &self.now);
        let files = TrustedFiles::new();
        let _lock = lock()?;
        let firewall = if wanted.firewall.is_some() {
            firewall_rules(device, FirewallRulesUse::Restore)?
        } else {
            None
        };
        let mut latest = current(&files, &Tailscaled::read()?, firewall)?;
        latest.created.clone_from(&now.created);
        if latest != *now {
            return Err(
                "the configuration changed in the meantime; nothing was restored, try again".into(),
            );
        }
        let firewall_change = now
            .firewall
            .as_ref()
            .zip(wanted.firewall.as_ref())
            .filter(|(old, new)| old != new);
        let pending = firewall_change
            .map(|(_, new)| replace_firewall(new, device))
            .transpose()?
            .flatten();
        // tailscaled takes its settings as one change, so it comes last and needs no undo.
        if let Err(error) = files
            .write(&wanted.trusted)
            .and_then(|()| local_api("PATCH", "prefs", Some(&self.settings)))
        {
            let undone = files.write(&now.trusted).and_then(|()| {
                if let Some((old, _)) = firewall_change {
                    replace_firewall(old, device)?;
                }
                Ok(())
            });
            return Err(match undone {
                Ok(()) => format!("{error}; the previous configuration is back"),
                Err(undo) => {
                    format!("{error}; bringing the previous configuration back failed too: {undo}")
                }
            });
        }
        Ok(pending)
    }
}

fn restore(
    source: &str,
    yes: bool,
    preview: &Preview,
    apply: impl FnOnce() -> Result<Option<u64>, String>,
) -> Result<(), String> {
    if !show_preview(preview, "This device already matches the backup.") {
        return Ok(());
    }
    if !yes && !confirmed(source)? {
        return Err("nothing was changed".into());
    }
    let pending = apply()?;
    say("Restored.");
    if let Some(seconds) = pending {
        let confirm = if cfg!(target_os = "linux") {
            "palladium-firewalld confirm"
        } else {
            "ztnet firewall confirm"
        };
        say(&format!(
            "The firewall rules came from a remote session. Run `{confirm}` within {seconds} seconds, or the previous rules come back."
        ));
    }
    Ok(())
}

fn show_preview(preview: &Preview, unchanged: &str) -> bool {
    for skip in &preview.skipped {
        say(&format!("Skipped: {skip}"));
    }
    if preview.changes.is_empty() {
        say(unchanged);
        return false;
    }
    say(&format!("From the backup of {}:", preview.created));
    for line in &preview.changes {
        say(&format!("  {line}"));
    }
    true
}

fn confirmed(source: &str) -> Result<bool, String> {
    if source == "-" || !io::stdin().is_terminal() {
        return Err("add --yes to restore without being asked".into());
    }
    complain("Replace the current configuration? [y/N]");
    let mut answer = String::new();
    io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(|error| error.to_string())?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
}

/// What a restore changes, one line each.
fn differences(now: &Backup, wanted: &Backup) -> Vec<String> {
    let mut lines = Vec::new();
    let find = |rules: &Rules, app: &str| rules.apps.iter().find(|rule| rule.app == app).cloned();
    if let Some((old_rules, new_rules)) = now.firewall.as_ref().zip(wanted.firewall.as_ref()) {
        for rule in &new_rules.apps {
            let old = find(old_rules, &rule.app);
            if old.as_ref() != Some(rule) {
                let old = old.map_or_else(|| "no rule".into(), |old| describe(&old));
                lines.push(format!("{}: {old} -> {}", rule.app, describe(rule)));
            }
        }
        for rule in &old_rules.apps {
            if find(new_rules, &rule.app).is_none() {
                lines.push(format!("{}: {} -> no rule", rule.app, describe(rule)));
            }
        }
    }
    let switch = |on: bool| if on { "on" } else { "off" }.to_string();
    let or_none = |text: String| if text.is_empty() { "none".into() } else { text };
    let networks = |trusted: &Trusted| {
        or_none(
            trusted
                .networks
                .iter()
                .map(|network| {
                    format!(
                        "{} (Wi-Fi {}, {} {})",
                        network.name,
                        if network.ssid.is_empty() {
                            "any"
                        } else {
                            &network.ssid
                        },
                        network.check,
                        network.pin
                    )
                })
                .collect::<Vec<_>>()
                .join(", "),
        )
    };
    let home = |home| match home {
        Home::Pause => "pause".to_string(),
        Home::Exit => "exit node off".to_string(),
    };
    let settings = |backup: &Backup| {
        [
            ("Trusted networks", networks(&backup.trusted)),
            ("Pause At Home", switch(backup.trusted.enabled)),
            ("At home", home(backup.trusted.home)),
            ("Control server", backup.network.control_url.clone()),
            ("Exit node", or_none(backup.network.exit_node.clone())),
            (
                "Local network access with an exit node",
                switch(backup.network.exit_node_lan_access),
            ),
            ("Tailnet DNS", switch(backup.network.accept_dns)),
            ("Accepted routes", switch(backup.network.accept_routes)),
        ]
    };
    let url = &wanted.network.control_url;
    if *url != now.network.control_url && url.starts_with("http://") {
        lines.push(format!(
            "Warning: {url} is not encrypted, so someone on the way can pose as it"
        ));
    }
    for ((name, old), (_, new)) in settings(now).into_iter().zip(settings(wanted)) {
        if old != new {
            lines.push(format!("{name}: {old} -> {new}"));
        }
    }
    lines
}

fn describe(rule: &AppRule) -> String {
    let mode = match rule.mode {
        Mode::Allow => "Allow Everything".into(),
        Mode::Block => "Block Everything".into(),
        Mode::Limit => format!("Only These Sites ({})", rule.sites.join(", ")),
        #[cfg(target_os = "linux")]
        Mode::Except => format!("Everything Except These Sites ({})", rule.sites.join(", ")),
    };
    if rule.skip_exit {
        format!("{mode}, outside the exit node")
    } else {
        mode
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Vectors {
        valid: Value,
        refused: Vec<Refused>,
    }

    /// `path` of the valid document set to `value` makes it one that must be refused.
    #[derive(Deserialize)]
    struct Refused {
        name: String,
        path: String,
        value: Value,
    }

    fn vectors() -> Vectors {
        serde_json::from_str(include_str!("../../../spec/backup/vectors.json")).expect("vectors")
    }

    fn valid() -> Value {
        let mut document = vectors().valid;
        document["platform"] = json!(PLATFORM);
        document
    }

    #[test]
    fn follows_the_shared_vectors() {
        let valid = valid();
        let backup = parse(&valid.to_string()).expect("valid");
        assert_eq!(serde_json::to_value(&backup).expect("json"), valid);
        for case in vectors().refused {
            let mut document = valid.clone();
            let (parent, key) = case.path.rsplit_once('/').expect("a path");
            document.pointer_mut(parent).expect("the path's parent")[key] = case.value;
            assert!(parse(&document.to_string()).is_err(), "{}", case.name);
        }
        let text = valid.to_string();
        assert!(parse(&text[..text.len() / 2]).is_err(), "cut short");
        assert!(parse("[]").is_err(), "not an object");
        let mut other = valid;
        other["platform"] = json!("android");
        assert_eq!(
            parse(&other.to_string()).expect_err("another platform"),
            format!("made on \"android\", not {PLATFORM}")
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_network_only_backup_leaves_firewall_rules_alone() {
        let mut document = valid();
        let with_firewall = parse(&document.to_string()).expect("with firewall");
        document.as_object_mut().expect("backup").remove("firewall");
        let without_firewall = parse(&document.to_string()).expect("without firewall");
        assert_eq!(
            serde_json::to_value(&without_firewall).expect("json"),
            document
        );
        assert!(differences(&with_firewall, &without_firewall).is_empty());
        assert!(differences(&without_firewall, &with_firewall).is_empty());
        document["firewall"] = Value::Null;
        assert!(parse(&document.to_string()).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn keeps_palladium_site_rules_in_a_backup() {
        let result = json!({"apps": [
            {"app": "org.example.Chat", "mode": "except", "sites": ["chat.example", "fd00::/8"]},
            {"app": "org.example.Sync", "mode": "limit", "sites": ["192.168.10.0/24"], "skip_exit": true}
        ]});
        let rules = read_firewall_rules(result.clone()).expect("Palladium rules response");
        let mut document = valid();
        document["firewall"] = result;
        let backup = parse(&document.to_string()).expect("Palladium document");
        assert_eq!(backup.firewall.as_ref(), Some(&rules));
        assert_eq!(serde_json::to_value(&backup).expect("json"), document);
        document["firewall"]["apps"][0]["sites"] = json!([]);
        assert!(parse(&document.to_string()).is_err());
    }

    #[test]
    fn current_firewall_rules_require_an_explicit_valid_list() {
        for value in [
            Value::Null,
            json!({}),
            json!({"apps": null}),
            json!({"apps": [{"app": "org.example.Chat", "mode": "limit", "sites": ["bad site"]}]}),
            json!({"apps": [
                {"app": "org.example.Chat", "mode": "allow"},
                {"app": "org.example.Chat", "mode": "block"}
            ]}),
        ] {
            assert!(read_firewall_rules(value.clone()).is_err(), "{value}");
        }
        assert!(
            read_firewall_rules(json!({"apps": []}))
                .expect("an explicit empty list")
                .apps
                .is_empty()
        );
    }

    fn tailscaled(state: &str) -> Tailscaled {
        Tailscaled {
            preferences: json!({
                "ControlURL": "", "ExitNodeID": "", "InternalExitNodePrior": "n2", "CorpDNS": true,
                "RouteAll": false, "ExitNodeAllowLANAccess": true,
                "Config": { "PrivateNodeKey": "privkey:secret" },
            }),
            status: json!({
                "BackendState": state,
                "Peer": {
                    "a": { "ID": "n1", "DNSName": "nas.tailnet.example." },
                    "b": { "ID": "n2", "DNSName": "exit.tailnet.example.", "ExitNodeOption": true },
                },
            }),
        }
    }

    #[test]
    fn reads_network_settings() {
        let network = tailscaled("Running").network(false);
        assert_eq!(network.control_url, HOSTED);
        assert_eq!(network.exit_node, "");
        assert!(network.accept_dns && network.exit_node_lan_access && !network.accept_routes);
        let paused = tailscaled("Running").network(true);
        assert_eq!(paused.exit_node, "exit.tailnet.example");
    }

    #[test]
    fn skips_what_this_network_does_not_have() {
        let running = tailscaled("Running");
        let now = running.network(false);
        let mut wanted = now.clone();
        wanted.exit_node = "exit.tailnet.example".into();
        let (change, skipped) = running.change(&wanted, &now);
        assert_eq!(change["ExitNodeID"], "n2");
        assert!(skipped.is_empty());

        wanted.exit_node = "nas.tailnet.example".into();
        wanted.control_url = "https://headscale.example.lan".into();
        let (change, skipped) = running.change(&wanted, &now);
        assert_eq!(change.get("ExitNodeIDSet"), None);
        assert_eq!(change.get("ControlURLSet"), None);
        assert_eq!(skipped.len(), 2);

        let (change, _) = tailscaled("NeedsLogin").change(&wanted, &now);
        assert_eq!(change["ControlURL"], "https://headscale.example.lan");
    }
}
