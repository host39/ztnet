//! The apps of the Start menu. A desktop app is known by its program's path, a Store app by its
//! package family name.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use ztnet_windows::{Icon, StartApp, start_apps};

use crate::apps::{App, data_url};
use crate::windows::program::resolve;

/// The publishers of the packages that come with Windows.
const MICROSOFT: [&str; 2] = ["8wekyb3d8bbwe", "cw5n1h2txyewy"];

pub fn apps() -> Vec<App> {
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let mut found: BTreeMap<String, App> = BTreeMap::new();
    for entry in start_apps() {
        let Some(id) = id(&entry, &windows) else {
            continue;
        };
        found.entry(id.to_lowercase()).or_insert_with(|| App {
            system: system(&id, &windows),
            uncovered: false,
            webview: brings_webview(&id),
            icon: entry.icon.as_ref().and_then(encode).unwrap_or_default(),
            name: entry.name,
            id,
        });
    }
    if let Some(id) = shared_webview() {
        found.entry(id.to_lowercase()).or_insert_with(|| App {
            system: false,
            uncovered: false,
            webview: false,
            icon: String::new(),
            name: "Microsoft Edge WebView2".into(),
            id,
        });
    }
    found.into_values().collect()
}

/// A Store app's folder cannot be listed, so only programs are looked at.
fn brings_webview(id: &str) -> bool {
    id.contains('\\')
        && Path::new(id)
            .parent()
            .is_some_and(|folder| folder.join("WebView2Loader.dll").is_file())
}

/// The newest `msedgewebview2.exe` of the runtime that apps share.
fn shared_webview() -> Option<String> {
    let programs = std::env::var_os("ProgramFiles(x86)")?;
    let folder = PathBuf::from(programs).join(r"Microsoft\EdgeWebView\Application");
    let newest = fs::read_dir(folder)
        .ok()?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter_map(|version| {
            let numbers: Vec<u64> = version
                .file_name()?
                .to_str()?
                .split('.')
                .map(str::parse)
                .collect::<Result<_, _>>()
                .ok()?;
            let program = version.join("msedgewebview2.exe");
            program.is_file().then_some((numbers, program))
        })
        .max()?;
    resolve(&newest.1).ok()
}

/// What the firewall knows the app by, or nothing for an entry a rule cannot be about.
fn id(entry: &StartApp, windows: &str) -> Option<String> {
    if entry.target.is_empty() {
        let (family, _) = entry.app_user_model_id.split_once('!')?;
        return Some(family.into());
    }
    let target = Path::new(&entry.target);
    let file = target.file_name()?.to_str()?.to_lowercase();
    if file == "update.exe" {
        return resolve(&started(target, &entry.arguments)?).ok();
    }
    // A shortcut that hands work to a shell or a browser is not the app it is named after, and a
    // rule for it would hold for all of them.
    let borrowed = !entry.arguments.is_empty() && inside(&entry.target, windows);
    if borrowed || file.ends_with("_proxy.exe") || file.starts_with("unins") {
        return None;
    }
    resolve(target).ok()
}

/// `Update.exe --processStart Chat.exe` starts the newest `app-<version>\Chat.exe` next to it.
fn started(updater: &Path, arguments: &str) -> Option<PathBuf> {
    let (_, rest) = arguments.split_once("--processStart")?;
    let rest = rest.trim_start_matches([' ', '=']);
    let name = match rest.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => rest.split(' ').next()?,
    };
    let mut programs: Vec<PathBuf> = fs::read_dir(updater.parent()?)
        .ok()?
        .filter_map(|folder| folder.ok().map(|folder| folder.path()))
        .filter(|folder| {
            let version = folder.file_name().and_then(|name| name.to_str());
            version.is_some_and(|version| version.starts_with("app-"))
        })
        .map(|folder| folder.join(name))
        .filter(|program| program.is_file())
        .collect();
    programs.sort_by_key(|program| program.metadata().and_then(|file| file.modified()).ok());
    programs.pop()
}

fn inside(path: &str, folder: &str) -> bool {
    path.get(..folder.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(folder))
        && path[folder.len()..].starts_with('\\')
}

/// Whether the app came with Windows.
fn system(id: &str, windows: &str) -> bool {
    match id.rsplit_once('_') {
        Some((_, publisher)) if !id.contains('\\') => MICROSOFT.contains(&publisher),
        _ => {
            inside(id, windows)
                || id
                    .to_lowercase()
                    .ends_with(r"\microsoft\edge\application\msedge.exe")
        }
    }
}

fn encode(icon: &Icon) -> Option<String> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, icon.width, icon.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&icon.pixels).ok()?;
    writer.finish().ok()?;
    Some(data_url("png", &bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS: &str = r"C:\Windows";

    fn entry(target: &str, arguments: &str, id: &str) -> StartApp {
        StartApp {
            name: "App".into(),
            target: target.into(),
            arguments: arguments.into(),
            app_user_model_id: id.into(),
            icon: None,
        }
    }

    #[test]
    fn names_apps_as_the_firewall_does() {
        let store = entry("", "", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify");
        assert_eq!(
            id(&store, WINDOWS).as_deref(),
            Some("SpotifyAB.SpotifyMusic_zpdnekdrzrea0")
        );
        let notepad = entry(r"C:\Windows\notepad.exe", "", "Microsoft.Notepad");
        let id_of = |entry| id(&entry, WINDOWS).map(|id| id.to_lowercase());
        assert_eq!(id_of(notepad).as_deref(), Some(r"c:\windows\notepad.exe"));
        let prompt = entry(r"C:\Windows\System32\cmd.exe", "/k setup.bat", "Prompt");
        assert_eq!(id_of(prompt), None);
        assert_eq!(id_of(entry("https://example.com", "", "Page")), None);
    }

    #[test]
    fn follows_an_updater_to_its_app() {
        let root = std::env::temp_dir().join(format!("ztnet-updater-{}", std::process::id()));
        fs::create_dir_all(root.join("app-1.0.9")).expect("folder");
        let app = root.join("app-1.0.9").join("Chat.exe");
        fs::write(&app, "MZ").expect("program");
        let updater = root.join("Update.exe");
        for arguments in [
            "--processStart Chat.exe",
            "--processStart \"Chat.exe\" --process-start-args x",
        ] {
            assert_eq!(started(&updater, arguments).as_ref(), Some(&app));
        }
        assert_eq!(started(&updater, "--checkForUpdate"), None);
        fs::remove_dir_all(&root).expect("clean");
    }

    #[test]
    fn tells_the_systems_apps_from_the_members() {
        for (id, expected) in [
            (r"C:\Windows\System32\mspaint.exe", true),
            (r"C:\WindowsApps\app.exe", false),
            (
                r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
                true,
            ),
            (r"C:\Program Files\Mozilla Firefox\firefox.exe", false),
            (r"C:\my_8wekyb3d8bbwe\app.exe", false),
            ("Microsoft.WindowsCalculator_8wekyb3d8bbwe", true),
            ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0", false),
        ] {
            assert_eq!(system(id, WINDOWS), expected, "{id}");
        }
    }
}
