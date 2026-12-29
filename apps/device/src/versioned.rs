//! Programs that keep each version in a folder of its own, where an update moves on to the next:
//! `app-1.2.3` (Discord, Slack) and Microsoft's shared `EdgeWebView\Application\1.2.3.4`.

use std::fs;
use std::path::{Component, Path, PathBuf};

/// The program in every version's folder, the newest last. Empty when `path` has no version.
pub fn all(path: &Path) -> Vec<PathBuf> {
    let parts: Vec<Component<'_>> = path.components().collect();
    let names: Vec<&str> = parts
        .iter()
        .map(|part| part.as_os_str().to_str().unwrap_or_default())
        .collect();
    let Some(index) = (0..names.len()).find(|index| version(&names[..=*index]).is_some()) else {
        return Vec::new();
    };
    let above: PathBuf = parts[..index].iter().collect();
    let below: PathBuf = parts[index + 1..].iter().collect();
    let mut programs: Vec<(Vec<u64>, PathBuf)> = fs::read_dir(&above)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|folder| {
            let name = folder.file_name();
            let mut there = names[..index].to_vec();
            there.push(name.to_str()?);
            let numbers = version(&there)?;
            let program = folder.path().join(&below);
            program.is_file().then_some((numbers, program))
        })
        .collect();
    programs.sort();
    programs.into_iter().map(|(_, program)| program).collect()
}

/// The numbers of the version that the last of `names` is the folder of.
fn version(names: &[&str]) -> Option<Vec<u64>> {
    let (name, above) = names.split_last()?;
    let numbers = if let Some(rest) = name.strip_prefix("app-") {
        rest.starts_with(|first: char| first.is_ascii_digit())
            .then_some(rest)?
    } else {
        let shared = matches!(above, [.., vendor, folder]
            if vendor.eq_ignore_ascii_case("EdgeWebView")
                && folder.eq_ignore_ascii_case("Application"));
        let dotted =
            name.contains('.') && name.chars().all(|one| one == '.' || one.is_ascii_digit());
        (shared && dotted).then_some(*name)?
    };
    let parts = numbers.split(|one: char| !one.is_ascii_digit());
    Some(parts.filter_map(|part| part.parse().ok()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders(name: &str, above: &[&str], versions: &[&str]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("ztnet-{name}-{}", std::process::id()));
        let above = above
            .iter()
            .fold(root.clone(), |path, part| path.join(part));
        for version in versions {
            fs::create_dir_all(above.join(version)).expect("folder");
            fs::write(above.join(version).join("web.exe"), "MZ").expect("program");
        }
        root
    }

    #[test]
    fn follows_an_app_to_its_next_version() {
        let root = folders("app", &[], &["app-1.0.9", "app-1.0.10", "packages"]);
        let programs = all(&root.join("app-1.0.9").join("web.exe"));
        let newest = root.join("app-1.0.10").join("web.exe");
        assert_eq!(programs, [root.join("app-1.0.9").join("web.exe"), newest]);
        fs::remove_dir_all(&root).expect("cleanup");
    }

    #[test]
    fn follows_the_shared_webview() {
        let above = ["EdgeWebView", "Application"];
        let root = folders(
            "webview",
            &above,
            &["99.0.1.1", "131.0.2.3", "SetupMetrics"],
        );
        let folder = root.join("EdgeWebView").join("Application");
        // The folder of an old version is gone after the next update.
        let programs = all(&folder.join("98.0.0.1").join("web.exe"));
        assert_eq!(programs.len(), 2);
        assert_eq!(
            programs.last(),
            Some(&folder.join("131.0.2.3").join("web.exe"))
        );
        assert!(all(&root.join("1.2.3").join("web.exe")).is_empty());
        fs::remove_dir_all(&root).expect("cleanup");
    }
}
