//! Which app a packet belongs to: the socket behind the packet (`/proc/net`), the process that
//! holds it (`/proc/<pid>/fd`), and that process's cgroup and executable. Desktop environments
//! start each app in its own systemd unit under the user's `app.slice`, so the unit name
//! carries the application ID.

use std::fs;
use std::net::IpAddr;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::packet::{Flow, ICMP, ICMPV6, TCP, UDP};

/// A cgroup the helper has seen sockets in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cgroup {
    /// Relative to the cgroup2 root, without the leading slash.
    pub path: String,
    /// The application ID from the app's systemd unit, when the cgroup is an app's.
    pub app_id: Option<String>,
    /// The executable of the process the helper looked at.
    pub executable: Option<String>,
}

/// The process side of `/proc`, rooted at `/proc` in production and at a directory in tests.
pub struct Processes {
    pub root: PathBuf,
}

impl Processes {
    pub fn new() -> Self {
        Self {
            root: PathBuf::from("/proc"),
        }
    }

    /// The cgroup of the process holding the socket that sent `flow`.
    pub fn owner(&self, flow: &Flow, uid: Option<u32>) -> Option<Cgroup> {
        let inode = self.socket_inode(flow)?;
        let pid = self.holder(inode, uid)?;
        let process = self.root.join(pid.to_string());
        let cgroup = fs::read_to_string(process.join("cgroup")).ok()?;
        let path = cgroup
            .lines()
            .find_map(|line| line.strip_prefix("0::/"))?
            .trim_end()
            .to_string();
        let executable = fs::read_link(process.join("exe")).ok().map(|path| {
            path.to_string_lossy()
                .trim_end_matches(" (deleted)")
                .to_string()
        });
        Some(Cgroup {
            app_id: app_id(&path),
            path,
            executable,
        })
    }

    /// The inode of the local socket bound to the flow's source.
    fn socket_inode(&self, flow: &Flow) -> Option<u64> {
        let tables: &[&str] = match (flow.protocol, flow.source.is_ipv4()) {
            (TCP, true) => &["tcp", "tcp6"],
            (TCP, false) => &["tcp6"],
            (UDP, true) => &["udp", "udp6"],
            (UDP, false) => &["udp6"],
            (ICMP, _) => &["icmp"],
            (ICMPV6, _) => &["icmp6"],
            _ => return None,
        };
        tables.iter().find_map(|table| {
            let text = fs::read_to_string(self.root.join("net").join(table)).ok()?;
            find_inode(&text, flow.source, flow.source_port)
        })
    }

    /// The first process with a descriptor for the socket. Only processes of the socket owner
    /// are searched when the kernel named the owner.
    fn holder(&self, inode: u64, uid: Option<u32>) -> Option<u32> {
        let target = format!("socket:[{inode}]");
        for entry in fs::read_dir(&self.root).ok()?.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<u32>().ok())
            else {
                continue;
            };
            if uid.is_some_and(|uid| {
                entry.metadata().map(|metadata| metadata.uid()).ok() != Some(uid)
            }) {
                continue;
            }
            let Ok(descriptors) = fs::read_dir(entry.path().join("fd")) else {
                continue;
            };
            let holds = descriptors.flatten().any(|descriptor| {
                fs::read_link(descriptor.path())
                    .is_ok_and(|link| link.as_os_str() == target.as_str())
            });
            if holds {
                return Some(pid);
            }
        }
        None
    }
}

/// Finds the inode in a `/proc/net/{tcp,udp,icmp}{,6}` table for a local address and port. A
/// socket bound to the wildcard address matches any local address, and IPv4 traffic of a dual
/// stack socket shows as an IPv4-mapped address in the IPv6 table.
pub fn find_inode(table: &str, address: IpAddr, port: u16) -> Option<u64> {
    let mut wildcard = None;
    for line in table.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let (Some(local), Some(inode)) = (fields.get(1), fields.get(9)) else {
            continue;
        };
        let Some((local_address, local_port)) = local.split_once(':') else {
            continue;
        };
        if u16::from_str_radix(local_port, 16).ok() != Some(port) {
            continue;
        }
        let Some(local_address) = proc_address(local_address) else {
            continue;
        };
        let Ok(inode) = inode.parse::<u64>() else {
            continue;
        };
        if inode == 0 {
            continue;
        }
        let mapped = match local_address {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4),
            IpAddr::V4(_) => None,
        };
        if local_address == address || mapped == Some(address) {
            return Some(inode);
        }
        if local_address.is_unspecified() {
            wildcard.get_or_insert(inode);
        }
    }
    wildcard
}

/// The kernel prints addresses as 32-bit words in host byte order.
fn proc_address(hex: &str) -> Option<IpAddr> {
    let words: Vec<u32> = (0..hex.len() / 8)
        .map(|index| u32::from_str_radix(hex.get(index * 8..index * 8 + 8)?, 16).ok())
        .collect::<Option<_>>()?;
    let octets: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
    match words.len() {
        1 => Some(IpAddr::from(<[u8; 4]>::try_from(octets).ok()?)),
        4 => Some(IpAddr::from(<[u8; 16]>::try_from(octets).ok()?)),
        _ => None,
    }
}

/// The application ID of an app's unit: the cgroup component right below a user's
/// `user@<uid>.service/app.slice`, named `app[-<launcher>]-<id>[-<random>].scope`,
/// `app[-<launcher>]-<id>[@<random>].service` or `app[-<launcher>]-<id>.slice`.
pub fn app_id(path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split('/').collect();
    let position = parts.windows(2).position(|pair| {
        pair[0].starts_with("user@") && pair[0].ends_with(".service") && pair[1] == "app.slice"
    })?;
    let unit = parts.get(position + 2)?;
    let (name, random) = if let Some(name) = unit.strip_suffix(".scope") {
        (name, true)
    } else if let Some(name) = unit.strip_suffix(".service") {
        (name.split_once('@').map_or(name, |(name, _)| name), false)
    } else {
        (unit.strip_suffix(".slice")?, false)
    };
    let mut fields: Vec<&str> = name.strip_prefix("app-")?.split('-').collect();
    if random && fields.len() > 1 {
        fields.pop();
    }
    let id = fields.last()?;
    unescape(id).filter(|id| !id.is_empty())
}

/// Undoes systemd's unit name escaping (`\x2d` for `-`).
fn unescape(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        if first == b'\\' && tail.first() == Some(&b'x') && tail.len() >= 3 {
            let hex = std::str::from_utf8(&tail[1..3]).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            rest = &tail[3..];
        } else {
            bytes.push(first);
            rest = tail;
        }
    }
    String::from_utf8(bytes).ok()
}

/// Escapes a string for a systemd unit name the way `systemd-escape` does.
pub fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for (index, byte) in text.bytes().enumerate() {
        let plain = byte.is_ascii_alphanumeric()
            || matches!(byte, b':' | b'_')
            || (byte == b'.' && index > 0);
        if plain {
            escaped.push(char::from(byte));
        } else {
            escaped.push_str(&format!("\\x{byte:02x}"));
        }
    }
    escaped
}

/// Whether a cgroup still exists under the cgroup2 root.
pub fn exists(root: &Path, path: &str) -> bool {
    root.join(path).is_dir()
}

/// How deep a cgroup sits: `user.slice` is level 1.
pub fn level(path: &str) -> usize {
    path.split('/').filter(|part| !part.is_empty()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_application_ids_from_units() {
        let base = "user.slice/user-1000.slice/user@1000.service/app.slice";
        let cases = [
            ("app-gnome-firefox-4321.scope", Some("firefox")),
            (
                "app-flatpak-org.mozilla.firefox-12.scope",
                Some("org.mozilla.firefox"),
            ),
            (
                "app-gnome-google\\x2dchrome-99.scope",
                Some("google-chrome"),
            ),
            (
                "app-org.gnome.Terminal.slice/vte-spawn-1.scope",
                Some("org.gnome.Terminal"),
            ),
            (
                "app-gnome-org.gnome.Nautilus@3.service",
                Some("org.gnome.Nautilus"),
            ),
            ("app-firefox-7.scope", Some("firefox")),
            (
                "app-ztnet-\\x2fusr\\x2fbin\\x2fcurl-5.scope",
                Some("/usr/bin/curl"),
            ),
            ("dbus.socket", None),
        ];
        for (unit, expected) in cases {
            assert_eq!(
                app_id(&format!("{base}/{unit}")).as_deref(),
                expected,
                "{unit}"
            );
        }
        assert_eq!(app_id("user.slice/user-1000.slice/session-2.scope"), None);
        assert_eq!(app_id("system.slice/sshd.service"), None);
    }

    #[test]
    fn escapes_like_systemd() {
        assert_eq!(escape("google-chrome"), "google\\x2dchrome");
        assert_eq!(escape("/usr/bin/curl"), "\\x2fusr\\x2fbin\\x2fcurl");
        assert_eq!(escape(".hidden.app"), "\\x2ehidden.app");
        assert_eq!(unescape(&escape("a-b/c d")).as_deref(), Some("a-b/c d"));
    }

    #[test]
    fn finds_sockets_in_proc_tables() {
        let tcp = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:0035 00000000:0000 0A 00000000:00000000 00:00000000 00000000   101        0 1111 1 0 100 0 0 10 0
   1: 0200000A:9C40 010200C0:01BB 01 00000000:00000000 00:00000000 00000000  1000        0 2222 1 0 20 4 30 10 -1";
        assert_eq!(
            find_inode(tcp, IpAddr::from([10, 0, 0, 2]), 40000),
            Some(2222)
        );
        assert_eq!(
            find_inode(tcp, IpAddr::from([127, 0, 0, 1]), 53),
            Some(1111)
        );
        assert_eq!(find_inode(tcp, IpAddr::from([10, 0, 0, 2]), 40001), None);
        let udp6 = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode ref pointer drops
  5: 00000000000000000000000000000000:A000 00000000000000000000000000000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 3333 2 0 0
  6: 0000000000000000FFFF00000200000A:A001 00000000000000000000000000000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 4444 2 0 0";
        assert_eq!(
            find_inode(udp6, IpAddr::from([10, 0, 0, 9]), 0xa000),
            Some(3333)
        );
        assert_eq!(
            find_inode(udp6, IpAddr::from([10, 0, 0, 2]), 0xa001),
            Some(4444)
        );
    }

    #[test]
    fn levels_count_components() {
        assert_eq!(level("user.slice"), 1);
        assert_eq!(
            level("user.slice/user-1000.slice/user@1000.service/app.slice/app-a-1.scope"),
            5
        );
    }
}
