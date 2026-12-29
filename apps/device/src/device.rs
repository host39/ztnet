use serde_json::Value;

use crate::backup::{FirewallBackup, Home, read_firewall_rules};
use crate::control::Request;

/// The network this device is on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Here {
    /// Empty on a wired network, and where the system does not tell.
    pub ssid: String,
    /// The router check, `host:port`, and the pin of what answers there. Empty without an answer.
    pub check: String,
    pub pin: String,
    /// The name of the trusted network this is, or empty.
    pub trusted: String,
}

#[derive(Clone)]
pub enum FirewallRulesUse {
    Backup,
    Restore,
    #[cfg(target_os = "linux")]
    Preview(crate::rules::Rules),
}

/// What each system does its own way for the desktop app, and for backup and restore.
pub trait Device {
    fn firewall(&self, request: Request) -> Result<Value, String>;

    /// Some platforms use a separately installed service.
    fn optional_firewall(&self, request: Request) -> Result<Option<Value>, String> {
        self.firewall(request).map(Some)
    }

    /// Reads the complete saved policy for backup or restore preview.
    fn backup_firewall_rules(
        &self,
        _usage: FirewallRulesUse,
    ) -> Result<Option<FirewallBackup>, String> {
        self.optional_firewall(Request::Rules)?
            .map(|value| {
                read_firewall_rules(value)
                    .map(FirewallBackup::Legacy)
                    .map_err(|error| format!("cannot read the current firewall rules: {error}"))
            })
            .transpose()
    }

    /// Talks to tailscaled as the person who asked, where it matters who that is.
    fn as_member<T>(&self, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        work()
    }

    /// The on/off switch, which only the member turns. On at a trusted network waits there while
    /// Pause At Home is on.
    fn connect(&self, on: bool) -> Result<(), String>;

    /// None without a network.
    fn here(&self) -> Result<Option<Here>, String>;

    /// Trusts the current network; `any` accepts any Wi-Fi name with the same router. `check` is
    /// another device than the router to check.
    fn trust(&self, name: &str, any: bool, check: Option<&str>) -> Result<(), String>;

    fn distrust(&self, name: &str) -> Result<(), String>;

    /// Pause At Home.
    fn pause_on_trusted(&self, on: bool) -> Result<(), String>;

    fn at_home(&self, home: Home) -> Result<(), String>;

    /// Pauses or resumes the network after something changed.
    fn check(&self) -> Result<(), String>;
}
