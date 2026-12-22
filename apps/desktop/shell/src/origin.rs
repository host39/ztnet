//! Whether an app came with the system or the member installed it. Debian and Ubuntu do not
//! record that in one place, so it is read from what `dpkg`, `apt` and `snapd` keep.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

const DPKG: &str = "/var/lib/dpkg";
const APT: &str = "/var/lib/apt/extended_states";
const SNAP_SEED: &str = "/var/lib/snapd/seed/seed.yaml";
const SNAP_MENU: &str = "/var/lib/snapd/desktop/applications";
const MENU: &str = "/usr/share/applications/";

pub struct Origins {
    /// Desktop files under `/usr/share/applications` that packages of the system own.
    files: HashSet<String>,
    /// The snaps the system image came with.
    snaps: HashSet<String>,
}

impl Origins {
    pub fn read() -> Self {
        let text = |path: &str| fs::read_to_string(path).unwrap_or_default();
        let packages = system_packages(&text(&format!("{DPKG}/status")), &text(APT));
        let mut files = HashSet::new();
        for entry in fs::read_dir(format!("{DPKG}/info"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = entry.file_name();
            let Some(package) = name.to_str().and_then(|name| name.strip_suffix(".list")) else {
                continue;
            };
            if packages.contains(plain(package)) {
                let list = fs::read_to_string(entry.path()).unwrap_or_default();
                files.extend(
                    list.lines()
                        .filter(|line| line.starts_with(MENU) && line.ends_with(".desktop"))
                        .map(String::from),
                );
            }
        }
        Self {
            files,
            snaps: seeded(&text(SNAP_SEED)),
        }
    }

    /// Whether the app of this desktop file came with the system. What no package of the system
    /// owns is the member's: their own menu entries, Flatpaks, `/usr/local` and snaps.
    pub fn system(&self, path: &Path) -> bool {
        if path.starts_with(SNAP_MENU) {
            let name = path.file_name().and_then(|name| name.to_str());
            // `<snap>_<app>.desktop`; a snap's name has no underscore.
            return name
                .and_then(|name| name.split('_').next())
                .is_some_and(|snap| self.snaps.contains(snap));
        }
        path.to_str().is_some_and(|path| self.files.contains(path))
    }
}

/// A package name without its architecture (`:amd64`).
fn plain(name: &str) -> &str {
    name.split_once(':').map_or(name, |(name, _)| name)
}

/// The fields of each stanza of a control file.
fn stanzas(text: &str) -> impl Iterator<Item = HashMap<&str, &str>> {
    text.split("\n\n").map(|stanza| {
        stanza
            .lines()
            .filter(|line| !line.starts_with(' '))
            .filter_map(|line| line.split_once(':'))
            .map(|(field, value)| (field, value.trim()))
            .collect()
    })
}

/// The packages that came with the system: those Debian counts as its base, those the desktop's
/// own packages (`ubuntu-desktop`, `task-gnome-desktop`) ask for, and those `apt` added for
/// another package.
fn system_packages(status: &str, extended_states: &str) -> HashSet<String> {
    let mut found: HashSet<String> = stanzas(extended_states)
        .filter(|fields| fields.get("Auto-Installed") == Some(&"1"))
        .filter_map(|fields| fields.get("Package").map(ToString::to_string))
        .collect();
    for fields in stanzas(status) {
        let Some(name) = fields.get("Package") else {
            continue;
        };
        if matches!(
            fields.get("Priority"),
            Some(&("required" | "important" | "standard"))
        ) {
            found.insert((*name).to_string());
        }
        let section = fields.get("Section").copied().unwrap_or_default();
        if !matches!(
            section.rsplit('/').next(),
            Some("metapackages" | "metapackage" | "tasks")
        ) {
            continue;
        }
        let asked = ["Pre-Depends", "Depends", "Recommends"]
            .iter()
            .filter_map(|field| fields.get(field))
            .flat_map(|names| names.split([',', '|']))
            .filter_map(|name| name.split_whitespace().next());
        found.extend(asked.map(|name| plain(name).to_string()));
    }
    found
}

/// The snap names in the seed of a system image.
fn seeded(yaml: &str) -> HashSet<String> {
    yaml.lines()
        .filter_map(|line| line.trim_start_matches([' ', '-']).strip_prefix("name:"))
        .map(|name| name.trim().to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_systems_packages_from_the_members() {
        let status = "Package: ubuntu-desktop-minimal\nSection: metapackages\nPriority: optional\nDepends: gnome-shell (>= 40), eog | loupe:any\nRecommends: gnome-calculator\nDescription: The desktop\n Depends: not a field\n\n\
                      Package: gnome-calculator\nSection: gnome\nPriority: optional\n\n\
                      Package: info\nSection: doc\nPriority: standard\n\n\
                      Package: code\nSection: devel\nPriority: optional\nDepends: libnss3\n";
        let states = "Package: yelp\nArchitecture: amd64\nAuto-Installed: 1\n\nPackage: gimp\nArchitecture: amd64\nAuto-Installed: 0\n";
        let mut found: Vec<String> = system_packages(status, states).into_iter().collect();
        found.sort();
        assert_eq!(
            found,
            [
                "eog",
                "gnome-calculator",
                "gnome-shell",
                "info",
                "loupe",
                "yelp"
            ]
        );
    }

    #[test]
    fn tells_the_systems_apps_from_the_members() {
        let origins = Origins {
            files: HashSet::from(["/usr/share/applications/yelp.desktop".into()]),
            snaps: seeded(
                "snaps:\n  -\n    name: firefox\n    channel: stable\n  - name: snap-store\n",
            ),
        };
        for (path, system) in [
            ("/usr/share/applications/yelp.desktop", true),
            ("/usr/share/applications/code.desktop", false),
            ("/home/sam/.local/share/applications/yelp.desktop", false),
            (
                "/var/lib/flatpak/exports/share/applications/org.example.App.desktop",
                false,
            ),
            (
                "/var/lib/snapd/desktop/applications/firefox_firefox.desktop",
                true,
            ),
            (
                "/var/lib/snapd/desktop/applications/snap-store_ubuntu-software.desktop",
                true,
            ),
            (
                "/var/lib/snapd/desktop/applications/spotify_spotify.desktop",
                false,
            ),
        ] {
            assert_eq!(origins.system(Path::new(path)), system, "{path}");
        }
    }
}
