//! What the rules decide for one connection. nftables on Linux, the Windows Filtering Platform and
//! the packet filter on Android all have to decide the same; the shared test vectors check it.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::rules::{App, Mode, Network, Policy, Reason, same_app};

impl Network {
    pub fn contains(&self, address: IpAddr) -> bool {
        address.is_ipv4() == self.is_ipv4() && Self::new(address, self.prefix) == *self
    }
}

impl Policy {
    pub fn find(&self, app: &str) -> Option<(usize, &App)> {
        self.apps
            .iter()
            .enumerate()
            .find(|(_, rule)| same_app(&rule.app, app))
    }

    /// The rule for a process: its application IDs first, then the executable path.
    pub fn lookup(&self, app_ids: &[String], executable: Option<&str>) -> Option<(usize, &App)> {
        app_ids
            .iter()
            .find_map(|app| self.find(app))
            .or_else(|| executable.and_then(|path| self.find(path)))
    }

    pub fn verdict(&self, connection: &Connection) -> Verdict {
        let allow = |exit| Verdict {
            allow: true,
            reason: None,
            exit,
        };
        if connection.path != Scope::Internet {
            return allow(Exit::None);
        }
        let Some((_, app)) = connection.app.as_deref().and_then(|app| self.find(app)) else {
            return allow(Exit::Use);
        };
        let exit = if app.skip_exit { Exit::Skip } else { Exit::Use };
        let network_allowed = match connection.network {
            Some(Medium::Wifi) => app.wifi,
            Some(Medium::Mobile) => app.mobile,
            None => true,
        };
        if !network_allowed {
            return Verdict {
                allow: false,
                reason: Some(Reason::Network),
                exit,
            };
        }
        match app.mode {
            Mode::Allow => allow(exit),
            Mode::Block => Verdict {
                allow: false,
                reason: Some(Reason::App),
                exit,
            },
            #[cfg(target_os = "linux")]
            Mode::Except => {
                let listed = app
                    .networks
                    .iter()
                    .any(|network| network.contains(connection.destination))
                    || connection
                        .domain
                        .as_deref()
                        .is_some_and(|name| app.lists(name));
                if listed {
                    Verdict {
                        allow: false,
                        reason: Some(Reason::Except),
                        exit,
                    }
                } else {
                    allow(exit)
                }
            }
            Mode::Limit => {
                let listed = app
                    .networks
                    .iter()
                    .any(|network| network.contains(connection.destination))
                    || connection
                        .domain
                        .as_deref()
                        .is_some_and(|name| app.lists(name));
                if listed {
                    allow(exit)
                } else {
                    Verdict {
                        allow: false,
                        reason: Some(Reason::Sites),
                        exit,
                    }
                }
            }
        }
    }
}

/// One connection attempt, as the shared test vectors describe it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    /// `None` for anything that is not an app: system services, the kernel.
    #[serde(default)]
    pub app: Option<String>,
    pub destination: IpAddr,
    /// The name the destination was resolved from, when DNS showed it.
    #[serde(default)]
    pub domain: Option<String>,
    pub path: Scope,
    /// Android only.
    #[serde(default)]
    pub network: Option<Medium>,
}

/// Where a destination lies. Everything but the internet is always open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Internet,
    Tailnet,
    Lan,
    Dns,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Medium {
    Wifi,
    Mobile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    pub allow: bool,
    pub reason: Option<Reason>,
    pub exit: Exit,
}

/// Whether internet traffic uses the exit node: `none` off the internet, `skip` for Skip Exit
/// Node, `use` otherwise (it goes through the exit node when one is on).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Exit {
    None,
    Use,
    Skip,
}

/// The test vectors every system shares, with a program path of this system.
#[cfg(test)]
pub fn vectors() -> String {
    let shared = include_str!("../../../spec/firewall/vectors.json");
    if cfg!(windows) {
        shared.replace("/usr/bin/curl", r"C:\\Tools\\curl.exe")
    } else {
        shared.into()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::rules::Rules;

    fn rules(json: &str) -> Rules {
        serde_json::from_str(json).expect("rule document")
    }

    #[test]
    fn executable_paths_are_apps() {
        let (curl, wget) = if cfg!(windows) {
            (r"C:\Tools\curl.exe", r"C:\Tools\wget.exe")
        } else {
            ("/usr/bin/curl", "/usr/bin/wget")
        };
        let policy = rules(&json!({"apps": [{"app": curl, "mode": "block"}]}).to_string())
            .validate()
            .expect("valid");
        assert_eq!(
            policy
                .lookup(&["org.gnome.Terminal".into()], Some(curl))
                .map(|(index, _)| index),
            Some(0)
        );
        assert!(
            policy
                .lookup(&["org.gnome.Terminal".into()], Some(wget))
                .is_none()
        );
    }

    #[test]
    fn shared_vectors() {
        #[derive(Deserialize)]
        struct Case {
            name: String,
            connection: Connection,
            expect: Verdict,
        }
        #[derive(Deserialize)]
        struct Vectors {
            rules: Rules,
            cases: Vec<Case>,
        }
        let vectors: Vectors = serde_json::from_str(&vectors()).expect("vectors");
        let policy = vectors.rules.validate().expect("valid rules");
        assert!(!vectors.cases.is_empty());
        for case in vectors.cases {
            assert_eq!(
                policy.verdict(&case.connection),
                case.expect,
                "{}",
                case.name
            );
        }
    }
}
