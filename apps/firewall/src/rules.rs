//! The shared rule model (ADR-003): one JSON document per device, one entry per app, the same
//! format on Linux and Android. `Rules` is the document as stored; `Policy` is a validated copy
//! with parsed sites, the only form the helper enforces.

use std::collections::HashSet;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

/// The rule document, `/etc/ztnet/firewall.json` on Linux.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    #[serde(default)]
    pub apps: Vec<AppRule>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppRule {
    /// A desktop application ID or an absolute executable path on Linux, a package name on
    /// Android.
    pub app: String,
    pub mode: Mode,
    /// Domain names and CIDRs, only for `limit`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sites: Vec<String>,
    /// Android only; Linux keeps it in the document and ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub networks: Option<Networks>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skip_exit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Allow Everything.
    Allow,
    /// Block Everything.
    Block,
    /// Only These Sites.
    Limit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Networks {
    pub wifi: bool,
    pub mobile: bool,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RuleError {
    #[error("{0:?} is not an application ID or an absolute executable path")]
    App(String),
    #[error("{0} has more than one rule")]
    Duplicate(String),
    #[error("{0} is set to Only These Sites but lists no sites")]
    NoSites(String),
    #[error("{0} lists sites, which only Only These Sites uses")]
    UnusedSites(String),
    #[error("{site:?} for {app} is neither a domain name nor a CIDR")]
    Site { app: String, site: String },
}

/// An address range, with the host bits cleared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Network {
    pub address: IpAddr,
    pub prefix: u8,
}

impl Network {
    pub fn parse(text: &str) -> Option<Self> {
        let (address, prefix) = match text.split_once('/') {
            Some((address, prefix)) => (address.parse::<IpAddr>().ok()?, Some(prefix)),
            None => (text.parse::<IpAddr>().ok()?, None),
        };
        let bits = if address.is_ipv4() { 32 } else { 128 };
        let prefix = match prefix {
            Some(prefix) if prefix.bytes().all(|byte| byte.is_ascii_digit()) => {
                prefix.parse::<u8>().ok().filter(|prefix| *prefix <= bits)?
            }
            Some(_) => return None,
            None => bits,
        };
        Some(Self {
            address: mask(address, prefix),
            prefix,
        })
    }

    pub fn contains(&self, address: IpAddr) -> bool {
        address.is_ipv4() == self.address.is_ipv4() && mask(address, self.prefix) == self.address
    }

    pub fn is_ipv4(&self) -> bool {
        self.address.is_ipv4()
    }
}

impl std::fmt::Display for Network {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}/{}", self.address, self.prefix)
    }
}

fn mask(address: IpAddr, prefix: u8) -> IpAddr {
    match address {
        IpAddr::V4(address) => {
            let bits = u32::from(address);
            let kept = u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0);
            IpAddr::V4((bits & kept).into())
        }
        IpAddr::V6(address) => {
            let bits = u128::from(address);
            let kept = u128::MAX.checked_shl(128 - u32::from(prefix)).unwrap_or(0);
            IpAddr::V6((bits & kept).into())
        }
    }
}

/// A validated app rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub app: String,
    pub mode: Mode,
    pub networks: Vec<Network>,
    pub domains: Vec<String>,
    pub wifi: bool,
    pub mobile: bool,
    pub skip_exit: bool,
}

impl App {
    /// Whether a listed domain covers `name`: the domain itself and its subdomains.
    pub fn lists(&self, name: &str) -> bool {
        self.domains.iter().any(|domain| covers(domain, name))
    }
}

pub fn covers(domain: &str, name: &str) -> bool {
    name == domain
        || name
            .strip_suffix(domain)
            .is_some_and(|rest| rest.ends_with('.'))
}

/// Rules that passed validation, in document order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Policy {
    pub apps: Vec<App>,
}

impl Rules {
    pub fn validate(&self) -> Result<Policy, RuleError> {
        let mut seen = HashSet::new();
        let mut apps = Vec::with_capacity(self.apps.len());
        for rule in &self.apps {
            if !valid_app(&rule.app) {
                return Err(RuleError::App(rule.app.clone()));
            }
            if !seen.insert(rule.app.as_str()) {
                return Err(RuleError::Duplicate(rule.app.clone()));
            }
            match (rule.mode, rule.sites.is_empty()) {
                (Mode::Limit, true) => return Err(RuleError::NoSites(rule.app.clone())),
                (Mode::Allow | Mode::Block, false) => {
                    return Err(RuleError::UnusedSites(rule.app.clone()));
                }
                _ => {}
            }
            let mut networks = Vec::new();
            let mut domains = Vec::new();
            for site in &rule.sites {
                if let Some(network) = Network::parse(site) {
                    networks.push(network);
                } else if let Some(domain) = domain(site) {
                    domains.push(domain);
                } else {
                    return Err(RuleError::Site {
                        app: rule.app.clone(),
                        site: site.clone(),
                    });
                }
            }
            networks.sort_by_key(|network| (network.is_ipv4(), network.address, network.prefix));
            networks.dedup();
            domains.sort();
            domains.dedup();
            let networks_allowed = rule.networks.unwrap_or(Networks {
                wifi: true,
                mobile: true,
            });
            apps.push(App {
                app: rule.app.clone(),
                mode: rule.mode,
                networks,
                domains,
                wifi: networks_allowed.wifi,
                mobile: networks_allowed.mobile,
                skip_exit: rule.skip_exit,
            });
        }
        Ok(Policy { apps })
    }
}

/// An application ID (reverse DNS or a plain desktop file name), an Android package name, or an
/// absolute executable path.
fn valid_app(app: &str) -> bool {
    if app.is_empty() || app.len() > 255 || app.chars().any(char::is_control) {
        return false;
    }
    if app.starts_with('/') {
        return !app.ends_with('/') && !app.split('/').any(|part| part == "." || part == "..");
    }
    app.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        && !app.starts_with(['.', '-'])
}

/// A lowercase domain name without the trailing dot, or `None`.
pub fn domain(text: &str) -> Option<String> {
    let name = text.strip_suffix('.').unwrap_or(text).to_ascii_lowercase();
    let label = |label: &str| {
        (1..=63).contains(&label.len())
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    let valid = !name.is_empty() && name.len() <= 253 && name.split('.').all(label);
    // A name made only of digits and dots is an address, not a domain.
    let numeric = name
        .bytes()
        .all(|byte| byte.is_ascii_digit() || byte == b'.');
    (valid && !numeric).then_some(name)
}

impl Policy {
    pub fn find(&self, app: &str) -> Option<(usize, &App)> {
        self.apps
            .iter()
            .enumerate()
            .find(|(_, rule)| rule.app == app)
    }

    /// The rule for a process: the application ID first, then the executable path.
    pub fn lookup(&self, app_id: Option<&str>, executable: Option<&str>) -> Option<(usize, &App)> {
        app_id
            .and_then(|app| self.find(app))
            .or_else(|| executable.and_then(|path| self.find(path)))
    }

    pub fn needs_dns(&self) -> bool {
        self.apps
            .iter()
            .any(|app| app.mode == Mode::Limit && !app.domains.is_empty())
    }

    /// What the rules decide for one connection. The nftables ruleset on Linux and the packet
    /// filter on Android both implement this; the shared test vectors check it.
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

/// Why an attempt was blocked; Activity shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    /// Block Everything.
    App,
    /// Android: the app may not use this network.
    Network,
    /// Only These Sites, and the destination is not one of them.
    Sites,
}

impl Reason {
    pub fn describe(self) -> &'static str {
        match self {
            Self::App => "app blocked",
            Self::Network => "network blocked",
            Self::Sites => "not in sites",
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(json: &str) -> Rules {
        serde_json::from_str(json).expect("rule document")
    }

    #[test]
    fn validation_refuses_bad_documents() {
        let cases = [
            (
                r#"{"apps":[{"app":"firefox","mode":"limit"}]}"#,
                "lists no sites",
            ),
            (
                r#"{"apps":[{"app":"firefox","mode":"block","sites":["a.com"]}]}"#,
                "only Only These Sites",
            ),
            (
                r#"{"apps":[{"app":"a","mode":"allow"},{"app":"a","mode":"block"}]}"#,
                "more than one rule",
            ),
            (
                r#"{"apps":[{"app":"x","mode":"limit","sites":["10.0.0.0/33"]}]}"#,
                "neither a domain",
            ),
            (
                r#"{"apps":[{"app":"x","mode":"limit","sites":["*.example.com"]}]}"#,
                "neither a domain",
            ),
            (
                r#"{"apps":[{"app":"x","mode":"limit","sites":["1.2.3"]}]}"#,
                "neither a domain",
            ),
            (
                r#"{"apps":[{"app":"../x","mode":"allow"}]}"#,
                "not an application ID",
            ),
            (
                r#"{"apps":[{"app":"/usr/bin/../x","mode":"allow"}]}"#,
                "not an application ID",
            ),
        ];
        for (json, message) in cases {
            let error = rules(json).validate().expect_err(json).to_string();
            assert!(error.contains(message), "{json}: {error}");
        }
        let unknown =
            serde_json::from_str::<Rules>(r#"{"apps":[{"app":"a","mode":"allow","extra":1}]}"#);
        assert!(unknown.is_err());
        let mode = serde_json::from_str::<Rules>(r#"{"apps":[{"app":"a","mode":"deny"}]}"#);
        assert!(mode.is_err());
    }

    #[test]
    fn sites_are_normalized() {
        let policy = rules(
            r#"{"apps":[{"app":"org.mozilla.firefox","mode":"limit",
                "sites":["Example.COM.","10.1.2.3/8","2001:db8::1/32","192.0.2.7","example.com"]}]}"#,
        )
        .validate()
        .expect("valid");
        let app = &policy.apps[0];
        assert_eq!(app.domains, ["example.com"]);
        let networks: Vec<String> = app.networks.iter().map(ToString::to_string).collect();
        assert_eq!(networks, ["2001:db8::/32", "10.0.0.0/8", "192.0.2.7/32"]);
        assert!(app.lists("www.example.com"));
        assert!(app.lists("example.com"));
        assert!(!app.lists("badexample.com"));
    }

    #[test]
    fn executable_paths_are_apps() {
        let policy = rules(r#"{"apps":[{"app":"/usr/bin/curl","mode":"block"}]}"#)
            .validate()
            .expect("valid");
        assert_eq!(
            policy
                .lookup(Some("org.gnome.Terminal"), Some("/usr/bin/curl"))
                .map(|(index, _)| index),
            Some(0)
        );
        assert!(
            policy
                .lookup(Some("org.gnome.Terminal"), Some("/usr/bin/wget"))
                .is_none()
        );
    }

    /// The test vectors Linux and Android share (`spec/firewall/vectors.json`).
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
        let vectors: Vectors =
            serde_json::from_str(include_str!("../../../spec/firewall/vectors.json"))
                .expect("vectors");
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
