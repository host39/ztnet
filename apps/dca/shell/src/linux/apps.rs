//! The installed desktop applications, by the application ID the firewall helper reads from
//! their cgroup.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::apps::{App, data_url};
use crate::linux::origin::Origins;

const SIZES: [&str; 5] = ["48x48", "64x64", "scalable", "128x128", "256x256"];
/// Larger icons are left out; the page shows a letter instead.
const MAX_ICON: u64 = 256 * 1024;

pub fn apps() -> Vec<App> {
    let data = data_directories();
    let origins = Origins::read();
    let broker = dbus_broker();
    let mut found: BTreeMap<String, App> = BTreeMap::new();
    // Earlier directories win, as in the desktop's own menu.
    for directory in &data {
        let root = directory.join("applications");
        let mut files = Vec::new();
        collect(&root, &mut files, 0);
        for path in files {
            let Some(id) = id(&root, &path) else { continue };
            if found.contains_key(&id) {
                continue;
            }
            let Some(entry) = fs::read_to_string(&path).ok().and_then(|text| parse(&text)) else {
                continue;
            };
            let icon = icon(&entry.icon, &data).unwrap_or_default();
            let name = entry.name;
            let system = origins.system(&path);
            let uncovered = entry.activated && uncovered(&id, broker, &data);
            let app = App {
                id,
                name,
                icon,
                system,
                uncovered,
                webview: false,
            };
            found.insert(app.id.clone(), app);
        }
    }
    found.into_values().collect()
}

fn data_directories() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let own =
        std::env::var_os("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from);
    let system = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let system = if system.is_empty() {
        "/usr/local/share:/usr/share".into()
    } else {
        system
    };
    let mut directories = vec![own.clone()];
    directories.extend(system.split(':').map(PathBuf::from));
    directories.extend([
        own.join("flatpak/exports/share"),
        PathBuf::from("/var/lib/flatpak/exports/share"),
        PathBuf::from("/var/lib/snapd/desktop"),
    ]);
    directories
}

fn collect(directory: &Path, files: &mut Vec<PathBuf>, depth: usize) {
    for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() && depth < 2 {
            collect(&path, files, depth + 1);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "desktop")
        {
            files.push(path);
        }
    }
}

/// The desktop file ID without its suffix; folders become dashes.
fn id(root: &Path, path: &Path) -> Option<String> {
    let name = path.strip_prefix(root).ok()?.to_str()?;
    Some(name.strip_suffix(".desktop")?.replace('/', "-"))
}

struct Entry {
    name: String,
    icon: String,
    /// The desktop starts it by asking D-Bus.
    activated: bool,
}

/// Whether the session's D-Bus is dbus-broker, which starts each service in a unit of its own.
/// dbus-daemon starts them all in its own unit, unless the service names a systemd unit.
fn dbus_broker() -> bool {
    let Ok(me) = fs::metadata("/proc/self") else {
        return false;
    };
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .any(|process| {
            process
                .metadata()
                .is_ok_and(|metadata| metadata.uid() == me.uid())
                && fs::read_to_string(process.path().join("comm"))
                    .is_ok_and(|name| name.trim() == "dbus-broker")
        })
}

/// Whether the unit D-Bus starts this app in does not name it. The firewall reads the name from
/// units called `app-…` and from the ones dbus-broker makes up.
fn uncovered(id: &str, broker: bool, data: &[PathBuf]) -> bool {
    let service = data.iter().find_map(|directory| {
        fs::read_to_string(directory.join(format!("dbus-1/services/{id}.service"))).ok()
    });
    let unit = service.as_deref().and_then(|text| {
        text.lines()
            .find_map(|line| line.trim().strip_prefix("SystemdService="))
    });
    match unit {
        Some(unit) => !unit.starts_with("app-"),
        None => !broker,
    }
}

/// Reads a desktop file, or nothing when menus do not show it.
fn parse(text: &str) -> Option<Entry> {
    let group = text
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['));
    let (mut name, mut icon) = (None, String::new());
    let (mut activated, mut flatpak) = (false, false);
    for line in group {
        match line
            .split_once('=')
            .map(|(key, value)| (key.trim(), value.trim()))
        {
            Some(("Name", value)) => name = Some(value.to_string()),
            Some(("Icon", value)) => icon = value.into(),
            Some(("DBusActivatable", value)) => activated = value == "true",
            // Flatpak starts its apps in units that name them.
            Some(("X-Flatpak", _)) => flatpak = true,
            Some(("Type", value)) if value != "Application" => return None,
            Some(("NoDisplay" | "Hidden", "true")) => return None,
            _ => {}
        }
    }
    Some(Entry {
        name: name?,
        icon,
        activated: activated && !flatpak,
    })
}

fn icon(name: &str, data: &[PathBuf]) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    if name.starts_with('/') {
        return encode(Path::new(name));
    }
    let themed = data.iter().flat_map(|directory| {
        SIZES.iter().flat_map(move |size| {
            ["png", "svg"].map(|extension| {
                directory.join(format!("icons/hicolor/{size}/apps/{name}.{extension}"))
            })
        })
    });
    let plain = data.iter().flat_map(|directory| {
        ["png", "svg"].map(|extension| directory.join(format!("pixmaps/{name}.{extension}")))
    });
    themed.chain(plain).find_map(|path| encode(&path))
}

fn encode(path: &Path) -> Option<String> {
    let kind = match path.extension()?.to_str()? {
        "png" => "png",
        "svg" => "svg+xml",
        _ => return None,
    };
    if fs::metadata(path).ok()?.len() > MAX_ICON {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    Some(data_url(kind, &bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_desktop_files() {
        let entry = parse(
            "[Desktop Entry]\nType=Application\nName=Firefox\nName[de]=Feuerfuchs\nIcon=firefox\n[Desktop Action new]\nName=New Window\n",
        )
        .expect("entry");
        assert_eq!(
            (entry.name.as_str(), entry.icon.as_str()),
            ("Firefox", "firefox")
        );
        let flatpak =
            "[Desktop Entry]\nName=Paint\nDBusActivatable=true\nX-Flatpak=org.example.Paint\n";
        assert!(parse(flatpak).is_some_and(|entry| !entry.activated));
        assert!(parse("[Desktop Entry]\nType=Link\nName=Page\n").is_none());
        assert!(parse("[Desktop Entry]\nName=Helper\nNoDisplay=true\n").is_none());
    }

    #[test]
    fn knows_the_apps_that_d_bus_starts_without_a_name() {
        let data = std::env::temp_dir().join(format!("ztnet-dbus-{}", std::process::id()));
        let services = data.join("dbus-1/services");
        fs::create_dir_all(&services).expect("services");
        for (id, unit) in [
            ("org.example.Plain", ""),
            (
                "org.example.Named",
                "SystemdService=app-org.example.Named.service\n",
            ),
            (
                "org.example.Other",
                "SystemdService=example-daemon.service\n",
            ),
        ] {
            let text = format!("[D-BUS Service]\nName={id}\n{unit}");
            fs::write(services.join(format!("{id}.service")), text).expect("service");
        }
        let data = [data];
        let uncovered = |id, broker| uncovered(id, broker, &data);
        assert!(uncovered("org.example.Plain", false));
        assert!(!uncovered("org.example.Plain", true));
        assert!(!uncovered("org.example.Named", false));
        assert!(uncovered("org.example.Other", true));
        fs::remove_dir_all(&data[0]).expect("clean");
    }

    #[test]
    fn names_apps_as_the_desktop_does() {
        let root = Path::new("/usr/share/applications");
        assert_eq!(
            id(root, &root.join("org.example.App.desktop")).as_deref(),
            Some("org.example.App")
        );
        assert_eq!(
            id(root, &root.join("kde/konsole.desktop")).as_deref(),
            Some("kde-konsole")
        );
    }
}
