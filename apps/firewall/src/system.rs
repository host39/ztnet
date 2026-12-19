//! What the helper reads from and runs on the host: `nft`, `ip`, the kernel and cgroup
//! requirements, `UID_MIN`, and logind's view of the caller's session.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::rules::Network;
use crate::ruleset::Routes;

/// Runs `nft -f -` with the given commands as one transaction.
pub fn nft(commands: &str) -> Result<(), String> {
    let mut child = Command::new("nft")
        .args(["-f", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot run nft: {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(commands.as_bytes())
            .map_err(|error| format!("cannot write to nft: {error}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|error| format!("nft failed: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

/// Whether the kernel holds ZTNET's table.
pub fn table_loaded() -> bool {
    Command::new("nft")
        .args(["list", "table", "inet", "ztnet"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// The unified cgroup hierarchy and a kernel with `socket cgroupv2` matching (5.13).
pub fn requirements(cgroup_root: &Path) -> Result<(), String> {
    if !cgroup_root.join("cgroup.controllers").is_file() {
        return Err(format!(
            "{} is not the unified cgroup v2 hierarchy; the ZTNET firewall needs cgroup v2",
            cgroup_root.display()
        ));
    }
    let release =
        fs::read_to_string("/proc/sys/kernel/osrelease").map_err(|error| error.to_string())?;
    if !kernel_supported(&release) {
        return Err(format!(
            "kernel {} is older than 5.13; the ZTNET firewall needs 5.13 or later",
            release.trim()
        ));
    }
    Ok(())
}

pub fn kernel_supported(release: &str) -> bool {
    let mut numbers = release
        .trim()
        .split(|character: char| !character.is_ascii_digit());
    let major: u32 = numbers
        .next()
        .and_then(|number| number.parse().ok())
        .unwrap_or(0);
    let minor: u32 = numbers
        .next()
        .and_then(|number| number.parse().ok())
        .unwrap_or(0);
    (major, minor) >= (5, 13)
}

/// `UID_MIN` from `/etc/login.defs`, 1000 when it is not set.
pub fn uid_min() -> u32 {
    fs::read_to_string("/etc/login.defs")
        .ok()
        .and_then(|text| login_defs_uid_min(&text))
        .unwrap_or(1000)
}

fn login_defs_uid_min(text: &str) -> Option<u32> {
    text.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        (words.next() == Some("UID_MIN"))
            .then(|| words.next()?.parse().ok())
            .flatten()
    })
}

/// The tailnet routes tailscaled installed in table 52 (peers and accepted subnet routes, not the
/// exit node's default route) and the directly connected LAN subnets of the main table.
pub fn routes() -> Routes {
    let mut routes = Routes::default();
    for family in ["-4", "-6"] {
        routes.tailnet.extend(ip_routes(
            &[family, "-j", "route", "show", "table", "52"],
            false,
        ));
        routes.lan.extend(ip_routes(
            &[family, "-j", "route", "show", "table", "main"],
            true,
        ));
    }
    routes
        .tailnet
        .sort_by_key(|network| (network.address, network.prefix));
    routes
        .lan
        .sort_by_key(|network| (network.address, network.prefix));
    routes
}

fn ip_routes(arguments: &[&str], connected: bool) -> Vec<Network> {
    let Ok(output) = Command::new("ip")
        .args(arguments)
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    parse_routes(&String::from_utf8_lossy(&output.stdout), connected)
}

/// Unicast destinations from `ip -j route`, without default routes. With `connected`, only routes
/// without a gateway that do not leave through a Tailscale interface.
pub fn parse_routes(json: &str, connected: bool) -> Vec<Network> {
    let Ok(serde_json::Value::Array(entries)) = serde_json::from_str::<serde_json::Value>(json)
    else {
        return Vec::new();
    };
    entries
        .iter()
        .filter(|entry| {
            entry
                .get("type")
                .and_then(|kind| kind.as_str())
                .is_none_or(|kind| kind == "unicast")
        })
        .filter(|entry| {
            !connected
                || (entry.get("gateway").is_none()
                    && !entry
                        .get("dev")
                        .and_then(|dev| dev.as_str())
                        .is_some_and(|dev| dev.starts_with("tailscale")))
        })
        .filter_map(|entry| entry.get("dst")?.as_str())
        .filter(|destination| *destination != "default")
        .filter_map(Network::parse)
        .filter(|network| !network.address.is_multicast())
        .collect()
}

/// Whether a caller sits at the device: its own logind session is local, or, for processes of
/// a user's service manager (desktop apps), the user has a local session. Anything else (an SSH
/// login, a process outside any session) counts as remote.
pub fn local_caller(pid: u32, uid: u32) -> bool {
    let Ok(cgroup) = fs::read_to_string(format!("/proc/{pid}/cgroup")) else {
        return false;
    };
    let sessions = Path::new("/run/systemd/sessions");
    if let Some(session) = cgroup.split('/').find_map(|part| {
        part.trim()
            .strip_prefix("session-")
            .and_then(|rest| rest.strip_suffix(".scope"))
    }) {
        return fs::read_to_string(sessions.join(session)).is_ok_and(|text| local_session(&text));
    }
    if !cgroup.contains(&format!("user@{uid}.service")) {
        return false;
    }
    let Ok(user) = fs::read_to_string(format!("/run/systemd/users/{uid}")) else {
        return false;
    };
    let list = user
        .lines()
        .find_map(|line| line.strip_prefix("SESSIONS="))
        .unwrap_or_default();
    list.split_whitespace().any(|session| {
        fs::read_to_string(sessions.join(session)).is_ok_and(|text| local_session(&text))
    })
}

/// A logind session file of a session on a seat that is not remote.
pub fn local_session(text: &str) -> bool {
    let value = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
    };
    value("REMOTE") != Some("1") && value("SEAT").is_some_and(|seat| !seat.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_versions() {
        assert!(kernel_supported("6.8.0-1017-azure\n"));
        assert!(kernel_supported("5.13.0"));
        assert!(!kernel_supported("5.10.0-28-amd64"));
        assert!(!kernel_supported("garbage"));
    }

    #[test]
    fn reads_uid_min() {
        assert_eq!(
            login_defs_uid_min("# UID_MIN 5\nUID_MIN\t\t 1000\nUID_MAX 60000\n"),
            Some(1000)
        );
        assert_eq!(login_defs_uid_min("UID_MAX 60000\n"), None);
    }

    #[test]
    fn reads_routes() {
        let table52 = r#"[{"dst":"default","dev":"tailscale0"},{"dst":"100.100.100.100","dev":"tailscale0"},
            {"dst":"10.20.0.0/16","dev":"tailscale0"},{"type":"throw","dst":"127.0.0.0/8"}]"#;
        let tailnet: Vec<String> = parse_routes(table52, false)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(tailnet, ["100.100.100.100/32", "10.20.0.0/16"]);
        let main = r#"[{"dst":"default","gateway":"192.168.1.1","dev":"eth0"},
            {"dst":"192.168.1.0/24","dev":"eth0","scope":"link"},{"dst":"100.64.0.0/10","dev":"tailscale0"},
            {"dst":"10.0.0.0/8","gateway":"192.168.1.2","dev":"eth0"},{"dst":"ff00::/8","dev":"eth0"}]"#;
        let lan: Vec<String> = parse_routes(main, true)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(lan, ["192.168.1.0/24"]);
        assert!(parse_routes("not json", true).is_empty());
    }

    #[test]
    fn local_sessions() {
        assert!(local_session("TYPE=wayland\nREMOTE=0\nSEAT=seat0\n"));
        assert!(!local_session(
            "TYPE=tty\nREMOTE=1\nREMOTE_HOST=192.0.2.1\n"
        ));
        assert!(!local_session("TYPE=tty\nREMOTE=0\n"));
    }
}
