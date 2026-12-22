//! The installed desktop applications, by the application ID the firewall helper reads from
//! their cgroup.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;

use crate::origin::Origins;

const SIZES: [&str; 5] = ["48x48", "64x64", "scalable", "128x128", "256x256"];
/// Larger icons are left out; the page shows a letter instead.
const MAX_ICON: u64 = 256 * 1024;

#[derive(Serialize)]
pub struct App {
    id: String,
    name: String,
    /// A data URL, or empty.
    icon: String,
    /// It came with the system; the others the member installed.
    system: bool,
}

#[tauri::command(async)]
pub fn apps() -> Vec<App> {
    let data = data_directories();
    let origins = Origins::read();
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
            let app = App {
                id,
                name,
                icon,
                system,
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
    for line in group {
        match line
            .split_once('=')
            .map(|(key, value)| (key.trim(), value.trim()))
        {
            Some(("Name", value)) => name = Some(value.to_string()),
            Some(("Icon", value)) => icon = value.into(),
            Some(("Type", value)) if value != "Application" => return None,
            Some(("NoDisplay" | "Hidden", "true")) => return None,
            _ => {}
        }
    }
    Some(Entry { name: name?, icon })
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
    Some(format!(
        "data:image/{kind};base64,{}",
        STANDARD.encode(bytes)
    ))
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
        assert!(parse("[Desktop Entry]\nType=Link\nName=Page\n").is_none());
        assert!(parse("[Desktop Entry]\nName=Helper\nNoDisplay=true\n").is_none());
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
