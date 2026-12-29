//! The shared rule model (ADR-003): one JSON document per device, one entry per app, the same
//! format on Linux and Android. `Rules` is the document as stored; `Policy` is a validated copy
//! with parsed sites, the only form the helper enforces.

use std::collections::HashSet;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

/// The rule document, `/etc/ztnet/firewall.json` on Linux, `C:\ProgramData\ZTNET\firewall.json`
/// on Windows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    #[serde(default)]
    pub apps: Vec<AppRule>,
}

#[cfg(any(windows, test))]
impl Rules {
    /// The rules named by the program each app runs now, where `current` knows one. Rules that
    /// turn out to be one app become the strictest of them: two site lists keep what both list,
    /// and block when that is nothing.
    pub fn followed(&self, current: impl Fn(&str) -> Option<String>) -> Self {
        let mut apps: Vec<AppRule> = Vec::new();
        for rule in &self.apps {
            let mut rule = rule.clone();
            if let Some(app) = current(&rule.app) {
                rule.app = app;
            }
            match apps.iter_mut().find(|one| same_app(&one.app, &rule.app)) {
                Some(one) => one.tighten(rule),
                None => apps.push(rule),
            }
        }
        Self { apps }
    }
}

#[cfg(any(windows, test))]
impl AppRule {
    fn tighten(&mut self, other: Self) {
        if other.mode.strictness() > self.mode.strictness() {
            *self = other;
        } else if self.mode == Mode::Limit && other.mode == Mode::Limit {
            self.sites.retain(|site| other.sites.contains(site));
            if self.sites.is_empty() {
                self.mode = Mode::Block;
            }
        }
    }
}

#[cfg(any(windows, test))]
impl Mode {
    fn strictness(self) -> u8 {
        match self {
            Self::Allow => 0,
            Self::Limit => 1,
            #[cfg(target_os = "linux")]
            Self::Except => 1,
            Self::Block => 2,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppRule {
    /// A desktop application ID or an absolute executable path on Linux, a package name on
    /// Android, an absolute executable path or a Store app's package family name on Windows.
    pub app: String,
    pub mode: Mode,
    /// Domain names and CIDRs for site rules.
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
    /// Palladium’s exclusion list on Linux.
    #[cfg(target_os = "linux")]
    Except,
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
    #[cfg(target_os = "linux")]
    #[error("{0} is set to Everything Except These Sites but lists no sites")]
    NoExclusions(String),
    #[cfg_attr(target_os = "linux", error("{0} lists sites outside a site rule"))]
    #[cfg_attr(
        not(target_os = "linux"),
        error("{0} lists sites, which only Only These Sites uses")
    )]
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
        Some(Self::new(address, prefix))
    }

    pub fn new(address: IpAddr, prefix: u8) -> Self {
        Self {
            address: mask(address, prefix),
            prefix,
        }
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

#[cfg(any(windows, test))]
impl App {
    /// Whether a listed domain covers `name`: the domain itself and its subdomains.
    pub fn lists(&self, name: &str) -> bool {
        self.domains.iter().any(|domain| covers(domain, name))
    }
}

#[cfg(any(windows, test))]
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
            if !seen.insert(app_key(&rule.app)) {
                return Err(RuleError::Duplicate(rule.app.clone()));
            }
            match (rule.mode, rule.sites.is_empty()) {
                (Mode::Limit, true) => return Err(RuleError::NoSites(rule.app.clone())),
                #[cfg(target_os = "linux")]
                (Mode::Except, true) => return Err(RuleError::NoExclusions(rule.app.clone())),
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

/// Windows does not tell upper and lower case apart in paths and package names.
fn app_key(app: &str) -> String {
    if cfg!(windows) {
        app.to_lowercase()
    } else {
        app.into()
    }
}

/// Whether two names mean the same app on this system.
#[cfg(any(windows, test))]
pub fn same_app(one: &str, other: &str) -> bool {
    one == other || app_key(one) == app_key(other)
}

/// `C:\...\program.exe`, with nothing in it that would mean another file.
fn windows_program(path: &str) -> bool {
    let Some((disk, rest)) = path.split_once(":\\") else {
        return false;
    };
    let name = |part: &str| {
        !part.is_empty()
            && !part.ends_with(['.', ' '])
            && !part.contains(['/', ':', '*', '?', '"', '<', '>', '|'])
    };
    disk.len() == 1
        && disk.bytes().all(|byte| byte.is_ascii_alphabetic())
        && rest.to_ascii_lowercase().ends_with(".exe")
        && rest.split('\\').all(name)
}

/// An application ID (reverse DNS or a plain desktop file name), an Android package name, or an
/// absolute executable path. On Windows the package family name of a Store app, or a path.
fn valid_app(app: &str) -> bool {
    if app.is_empty() || app.len() > 255 || app.chars().any(char::is_control) {
        return false;
    }
    if cfg!(windows) && app.contains(['\\', '/']) {
        return windows_program(app);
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

/// Why an attempt was blocked; Activity shows it.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    /// Block Everything.
    App,
    /// Android: the app may not use this network.
    Network,
    /// Only These Sites, and the destination is not one of them.
    Sites,
    #[cfg(target_os = "linux")]
    Except,
}

#[cfg(windows)]
impl Reason {
    pub fn describe(self) -> &'static str {
        match self {
            Self::App => "app blocked",
            Self::Network => "network blocked",
            Self::Sites => "not in sites",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(json: &str) -> Rules {
        serde_json::from_str(json).expect("rule document")
    }

    #[test]
    fn keeps_one_rule_for_an_app_with_two_versions() {
        let rule = |app: &str, mode| AppRule {
            app: app.into(),
            mode,
            sites: Vec::new(),
            networks: None,
            skip_exit: false,
        };
        let rules = Rules {
            apps: vec![
                rule("/app-1/chat", Mode::Allow),
                rule("/app-2/chat", Mode::Block),
                rule("/app-3/chat", Mode::Limit),
                rule("/other", Mode::Allow),
            ],
        };
        let newest = |app: &str| app.ends_with("/chat").then(|| "/app-3/chat".to_string());
        assert_eq!(
            rules.followed(newest).apps,
            [
                rule("/app-3/chat", Mode::Block),
                rule("/other", Mode::Allow)
            ]
        );

        let limited = |app: &str, sites: &[&str]| AppRule {
            sites: sites.iter().map(ToString::to_string).collect(),
            ..rule(app, Mode::Limit)
        };
        let two = |first, second| {
            let apps = vec![
                limited("/app-1/chat", first),
                limited("/app-2/chat", second),
            ];
            Rules { apps }.followed(newest).apps
        };
        let both = two(&["a.example", "b.example"], &["b.example", "c.example"]);
        assert_eq!(both, [limited("/app-3/chat", &["b.example"])]);
        let none = two(&["a.example"], &["c.example"]);
        assert_eq!(none, [rule("/app-3/chat", Mode::Block)]);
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
                if cfg!(target_os = "linux") {
                    "outside a site rule"
                } else {
                    "only Only These Sites"
                },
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
    fn windows_programs_are_full_paths() {
        assert!(windows_program(r"C:\Program Files\Example\app.exe"));
        for path in [
            r"app.exe",
            r"\\server\share\app.exe",
            r"C:app.exe",
            r"C:\a\..\app.exe",
            r"C:\a\\app.exe",
            r"C:\a\app.exe:stream.exe",
            r"C:\a/app.exe",
            r"C:\a\readme.txt",
        ] {
            assert!(!windows_program(path), "{path}");
        }
    }
}
