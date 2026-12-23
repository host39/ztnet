//! The program files behind an app: a path, or everything in a Store app's package.

use std::fs;
use std::path::{Component, Path, PathBuf};

/// Packages keep their programs near the top.
const DEPTH: usize = 6;

/// Every program a rule for `app` holds for. Empty when the app is not on this computer; a path
/// always stands for itself, so the rule is there before the program is.
pub fn of(app: &str) -> Vec<PathBuf> {
    if !app.contains('\\') {
        return packaged(app);
    }
    let path = PathBuf::from(app);
    let mut programs = versions(&path);
    // A link or a short name is another path to the same program.
    if let Ok(real) = fs::canonicalize(&path)
        && let Some(real) = real.to_str().and_then(|real| real.strip_prefix(r"\\?\"))
    {
        programs.push(real.into());
    }
    programs.push(path);
    programs
}

/// Some apps (Discord, Slack) keep each version in a folder of its own, `app-1.2.3`, and an
/// update moves on to the next. The rule goes along.
fn versions(path: &Path) -> Vec<PathBuf> {
    let parts: Vec<Component<'_>> = path.components().collect();
    let Some(index) = parts
        .iter()
        .position(|part| version(part.as_os_str().to_str()))
    else {
        return Vec::new();
    };
    let above: PathBuf = parts[..index].iter().collect();
    let below: PathBuf = parts[index + 1..].iter().collect();
    entries(&above)
        .filter(|folder| version(folder.file_name().and_then(|name| name.to_str())))
        .map(|folder| folder.join(&below))
        .filter(|program| program.is_file())
        .collect()
}

fn version(name: Option<&str>) -> bool {
    name.and_then(|name| name.strip_prefix("app-"))
        .is_some_and(|rest| rest.starts_with(|first: char| first.is_ascii_digit()))
}

/// `Name_hash` is installed as `Name_1.2.3.4_x64__hash`, or without a version for Windows' own.
fn packaged(family: &str) -> Vec<PathBuf> {
    let Some((name, publisher)) = family.rsplit_once('_') else {
        return Vec::new();
    };
    let folder = |variable: &str, rest: &str| {
        std::env::var_os(variable).map(|folder| PathBuf::from(folder).join(rest))
    };
    let mut programs = Vec::new();
    for packages in [
        folder("ProgramFiles", "WindowsApps"),
        folder("SystemRoot", "SystemApps"),
    ]
    .into_iter()
    .flatten()
    {
        for package in entries(&packages) {
            let full = package.file_name().and_then(|name| name.to_str());
            if full.is_some_and(|full| belongs(full, name, publisher)) {
                collect(&package, DEPTH, &mut programs);
            }
        }
    }
    programs
}

fn belongs(full: &str, name: &str, publisher: &str) -> bool {
    let full = full.to_lowercase();
    full.starts_with(&format!("{}_", name.to_lowercase()))
        && full.ends_with(&format!("_{}", publisher.to_lowercase()))
}

fn collect(folder: &Path, depth: usize, programs: &mut Vec<PathBuf>) {
    for entry in entries(folder) {
        if entry.is_dir() {
            if depth > 0 {
                collect(&entry, depth - 1, programs);
            }
        } else if entry
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
        {
            programs.push(entry);
        }
    }
}

fn entries(folder: &Path) -> impl Iterator<Item = PathBuf> {
    let list = fs::read_dir(folder).into_iter().flatten();
    list.filter_map(|entry| entry.ok().map(|entry| entry.path()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_an_app_to_its_next_version() {
        let root = std::env::temp_dir().join(format!("ztnet-programs-{}", std::process::id()));
        for version in ["app-1.0.9", "app-1.1.0", "packages"] {
            fs::create_dir_all(root.join(version)).expect("folder");
            fs::write(root.join(version).join("Chat.exe"), "MZ").expect("program");
        }
        let app = root.join("app-1.0.9").join("Chat.exe");
        let programs = of(app.to_str().expect("path"));
        assert!(programs.contains(&app));
        assert!(programs.contains(&root.join("app-1.1.0").join("Chat.exe")));
        assert!(!programs.contains(&root.join("packages").join("Chat.exe")));
        fs::remove_dir_all(&root).expect("cleanup");
    }

    #[test]
    fn knows_the_folders_of_a_package() {
        let full = "SpotifyAB.SpotifyMusic_1.2.3.0_x64__zpdnekdrzrea0";
        assert!(belongs(full, "SpotifyAB.SpotifyMusic", "zpdnekdrzrea0"));
        assert!(!belongs(full, "SpotifyAB.Spotify", "zpdnekdrzrea0"));
        assert!(belongs("Example_abc", "example", "ABC"));
    }
}
