//! Which app a packet belongs to: the socket behind the packet (`/proc/net`), the process that
//! holds it (`/proc/<pid>/fd`), and that process's cgroup and executable. Desktop environments
//! start each app in its own systemd unit under the user's `app.slice`, so the unit name
//! carries the application ID.

use std::fs;
use std::net::IpAddr;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::packet::{Flow, ICMP, ICMPV6, TCP, UDP};

/// Where snapd keeps the desktop files of snaps.
const SNAP_MENU: &str = "/var/lib/snapd/desktop/applications";

/// How many processes to ask for the AppImage they run from.
const MAX_PARENTS: usize = 8;

/// A cgroup the helper has seen sockets in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cgroup {
    /// Relative to the cgroup2 root, without the leading slash.
    pub path: String,
    /// The application IDs of the app the unit belongs to: the one in an app unit's name, or
    /// those of a snap's desktop files.
    pub app_ids: Vec<String>,
    /// The executable of the process the helper looked at.
    pub executable: Option<String>,
}

/// The process side of `/proc`, rooted at `/proc` in production and at a directory in tests.
pub struct Processes {
    pub root: PathBuf,
    pub snap_menu: PathBuf,
}

impl Processes {
    pub fn new() -> Self {
        Self {
            root: PathBuf::from("/proc"),
            snap_menu: PathBuf::from(SNAP_MENU),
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
        Some(Cgroup {
            app_ids: match snap_of(&path) {
                Some((snap, app)) => snap_ids(&self.snap_menu, snap, app),
                None => app_id(&path).into_iter().collect(),
            },
            path,
            executable: self.executable(pid),
        })
    }

    /// The program a process runs. A program inside an AppImage counts as the AppImage's file.
    fn executable(&self, pid: u32) -> Option<String> {
        let path = fs::read_link(self.root.join(pid.to_string()).join("exe")).ok()?;
        let path = path.to_string_lossy();
        let path = path.trim_end_matches(" (deleted)");
        Some(
            self.app_image(pid, path)
                .unwrap_or_else(|| path.to_string()),
        )
    }

    /// The AppImage a running program came from. An AppImage mounts itself on a new directory
    /// at every start and tells its programs both paths. Some programs write over their own
    /// environment, so the ones that started them are asked too.
    fn app_image(&self, pid: u32, executable: &str) -> Option<String> {
        let mut pid = pid;
        for _ in 0..MAX_PARENTS {
            let process = self.root.join(pid.to_string());
            let environment = fs::read(process.join("environ")).unwrap_or_default();
            if let Some(image) = image_of(&environment, executable) {
                return Some(image);
            }
            pid = parent(&fs::read_to_string(process.join("stat")).ok()?)?;
        }
        None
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

/// `APPIMAGE` of a process environment, when `executable` lies in that image's `APPDIR`.
fn image_of(environment: &[u8], executable: &str) -> Option<String> {
    let value = |name: &str| {
        environment.split(|byte| *byte == 0).find_map(|entry| {
            let entry = std::str::from_utf8(entry).ok()?;
            entry.strip_prefix(name)?.strip_prefix('=')
        })
    };
    let (image, directory) = (value("APPIMAGE")?, value("APPDIR")?);
    let mounted = directory.len() > 1 && Path::new(executable).starts_with(directory);
    (mounted && image.starts_with('/')).then(|| image.to_string())
}

/// The parent in `/proc/<pid>/stat`. The name before it may hold spaces and parentheses.
fn parent(stat: &str) -> Option<u32> {
    let (_, fields) = stat.rsplit_once(')')?;
    fields.split_whitespace().nth(1)?.parse().ok()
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
    let id = unescape(fields.last()?)?;
    // dbus-broker names a unit after the connection and the service it starts:
    // `app-dbus\x2d:1.2\x2dorg.example.App.slice`. It escapes the service's name itself first.
    let id = match id.strip_prefix("dbus-:") {
        Some(rest) => unescape(rest.split_once('-')?.1)?,
        None => id,
    };
    Some(id).filter(|id| !id.is_empty())
}

/// Whether a cgroup is the unit dbus-daemon starts its services in, where many apps share one
/// unit, so that no verdict for the unit fits them all.
pub fn shared(path: &str) -> bool {
    path.contains("/user@") && path.ends_with("/dbus.service")
}

/// The snap and its app in the unit snapd moves a snap's processes into:
/// `snap.<snap>.<app>-<uuid>.scope`, or `snap.<snap>.<app>.service`.
pub fn snap_of(path: &str) -> Option<(&str, &str)> {
    path.split('/').find_map(|unit| {
        let tag = unit.strip_prefix("snap.")?;
        let tag = match tag.strip_suffix(".scope") {
            Some(tag) => without_uuid(tag),
            None => tag.strip_suffix(".service")?,
        };
        tag.split_once('.')
    })
}

fn without_uuid(tag: &str) -> &str {
    let uuid = |text: &str| {
        text.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
    };
    match tag
        .len()
        .checked_sub(37)
        .and_then(|at| tag.split_at_checked(at))
    {
        Some((name, end)) if end.starts_with(['-', '.']) && uuid(&end[1..]) => name,
        _ => tag,
    }
}

/// The IDs of the desktop files that start this app of this snap. The file's name can differ
/// from the app's, so the fields inside decide.
fn snap_ids(menu: &Path, snap: &str, app: &str) -> Vec<String> {
    let mut ids: Vec<String> = fs::read_dir(menu)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let id = name.to_str()?.strip_suffix(".desktop")?;
            let text = fs::read_to_string(entry.path()).ok()?;
            starts(&text, snap, app).then(|| id.to_string())
        })
        .collect();
    ids.sort_unstable();
    ids
}

/// Whether a snap's desktop file starts `app` of `snap`. snapd writes both names into it;
/// without the app's name, the command it runs under `/snap/bin` tells.
fn starts(desktop_file: &str, snap: &str, app: &str) -> bool {
    let value = |key: &str| {
        desktop_file
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
    };
    if value("X-SnapInstanceName") != Some(snap) {
        return false;
    }
    if let Some(name) = value("X-SnapAppName") {
        return name == app;
    }
    let command = format!("/snap/bin/{snap}.{app}");
    let short = format!("/snap/bin/{snap}");
    value("Exec").is_some_and(|exec| {
        exec.split_whitespace()
            .any(|word| word == command || (snap == app && word == short))
    })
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
    fn finds_the_same_app_however_it_was_started() {
        let base = "user.slice/user-1000.slice/user@1000.service/app.slice";
        for unit in [
            "app-gnome-org.example.App-4321.scope",
            "app-dbus\\x2d:1.2\\x2dorg.example.App.slice/dbus-:1.2-org.example.App@0.service",
            "app-org.example.App@1.service",
        ] {
            assert_eq!(
                app_id(&format!("{base}/{unit}")).as_deref(),
                Some("org.example.App"),
                "{unit}"
            );
        }

        let dashed = "app-dbus\\x2d:1.2\\x2dorg.example.font\\x5cx2dviewer.slice";
        assert_eq!(
            app_id(&format!("{base}/{dashed}")).as_deref(),
            Some("org.example.font-viewer")
        );

        let menu = std::env::temp_dir().join(format!("ztnet-snaps-{}", std::process::id()));
        fs::create_dir_all(&menu).expect("menu");
        for (file, text) in [
            (
                "firefox_firefox.desktop",
                "[Desktop Entry]\nX-SnapInstanceName=firefox\nX-SnapAppName=firefox\nExec=/snap/bin/firefox %u\n",
            ),
            (
                "snap-store_ubuntu-software.desktop",
                "[Desktop Entry]\nX-SnapInstanceName=snap-store\nExec=env A=1 /snap/bin/snap-store.ubuntu-software %U\n",
            ),
            (
                "spotify_spotify.desktop",
                "[Desktop Entry]\nX-SnapInstanceName=spotify\nExec=/snap/bin/spotify\n",
            ),
        ] {
            fs::write(menu.join(file), text).expect("desktop file");
        }
        let ids = |unit: &str| {
            let path = format!("{base}/{unit}");
            let (snap, app) = snap_of(&path).expect("snap");
            snap_ids(&menu, snap, app)
        };
        assert_eq!(
            ids("snap.firefox.firefox-4706fe54-7802-4808-aa7e-ae8b567239e0.scope"),
            ["firefox_firefox"]
        );
        assert_eq!(
            ids("snap.snap-store.ubuntu-software.4706fe54-7802-4808-aa7e-ae8b567239e0.scope"),
            ["snap-store_ubuntu-software"]
        );
        assert_eq!(ids("snap.spotify.spotify.service"), ["spotify_spotify"]);
        assert!(ids("snap.firefox.geckodriver.service").is_empty());
        assert_eq!(snap_of(&format!("{base}/snapshot.scope")), None);
        assert!(shared(&format!("{base}/dbus.service")));
        assert!(!shared("system.slice/dbus.service"));
        fs::remove_dir_all(&menu).expect("clean");
    }

    #[test]
    fn finds_the_app_image_of_a_program() {
        let environment = b"HOME=/home/sam\0APPDIR=/tmp/.mount_PaintXYZ\0APPIMAGE=/home/sam/Apps/Paint.AppImage\0";
        let image = |executable| image_of(environment, executable);
        assert_eq!(
            image("/tmp/.mount_PaintXYZ/usr/bin/paint").as_deref(),
            Some("/home/sam/Apps/Paint.AppImage")
        );
        // A browser the AppImage opened inherits its environment, but is not part of it.
        assert_eq!(image("/usr/bin/firefox"), None);
        assert_eq!(image("/tmp/.mount_PaintXYZ2/paint"), None);
        assert_eq!(image_of(b"APPDIR=/\0APPIMAGE=/a\0", "/usr/bin/curl"), None);
        assert_eq!(image_of(b"APPIMAGE=/a\0", "/usr/bin/curl"), None);
        assert_eq!(parent("42 (a) b (c) S 7 42 42 0"), Some(7));
    }

    #[test]
    fn asks_the_parent_when_a_program_wrote_over_its_environment() {
        let root = std::env::temp_dir().join(format!("ztnet-proc-{}", std::process::id()));
        for (pid, parent, executable, environment) in [
            (
                "7",
                "1",
                "/tmp/.mount_P1/paint",
                "APPDIR=/tmp/.mount_P1\0APPIMAGE=/opt/P.AppImage\0",
            ),
            ("8", "7", "/tmp/.mount_P1/paint", "--type=utility"),
            ("9", "7", "/usr/bin/curl (deleted)", ""),
        ] {
            let process = root.join(pid);
            fs::create_dir_all(&process).expect("process");
            std::os::unix::fs::symlink(executable, process.join("exe")).expect("exe");
            fs::write(process.join("environ"), environment).expect("environ");
            fs::write(process.join("stat"), format!("{pid} (x) S {parent} 0")).expect("stat");
        }
        let processes = Processes {
            root: root.clone(),
            snap_menu: root.join("menu"),
        };
        assert_eq!(processes.executable(7).as_deref(), Some("/opt/P.AppImage"));
        assert_eq!(processes.executable(8).as_deref(), Some("/opt/P.AppImage"));
        assert_eq!(processes.executable(9).as_deref(), Some("/usr/bin/curl"));
        assert_eq!(processes.executable(10), None);
        fs::remove_dir_all(&root).expect("clean");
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
