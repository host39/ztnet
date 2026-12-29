//! The program files behind an app: a path, or everything in a Store app's package.

use std::fs;
use std::path::{Path, PathBuf};

use crate::versioned;

/// Packages keep their programs near the top.
const DEPTH: usize = 6;

/// Every program a rule for `app` holds for. Empty when the app is not on this computer; a path
/// always stands for itself, so the rule is there before the program is.
pub fn of(app: &str) -> Vec<PathBuf> {
    if !app.contains('\\') {
        return packaged(app);
    }
    let path = PathBuf::from(app);
    let mut programs = versioned::all(&path);
    // A link or a short name is another path to the same program.
    if let Ok(real) = fs::canonicalize(&path)
        && let Some(real) = real.to_str().and_then(|real| real.strip_prefix(r"\\?\"))
    {
        programs.push(real.into());
    }
    programs.push(path);
    programs
}

/// The newest version of a program that keeps each in a folder of its own.
pub fn current(app: &str) -> Option<String> {
    let newest = versioned::all(Path::new(app)).pop()?;
    newest.into_os_string().into_string().ok()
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
    fn knows_the_folders_of_a_package() {
        let full = "SpotifyAB.SpotifyMusic_1.2.3.0_x64__zpdnekdrzrea0";
        assert!(belongs(full, "SpotifyAB.SpotifyMusic", "zpdnekdrzrea0"));
        assert!(!belongs(full, "SpotifyAB.Spotify", "zpdnekdrzrea0"));
        assert!(belongs("Example_abc", "example", "ABC"));
    }
}
