//! ZTNET's helper on a computer (ADR-003, `docs/firewall.md`): it enforces the per-app rules and
//! answers the command line and the desktop app over a local API. On Linux it is
//! `ztnet-firewalld`, next to the `ztnet` command; on Windows it is all of `ztnet.exe`. On macOS
//! it is `ztnet` inside the app and has no firewall (ADR-010).

#[cfg_attr(
    all(target_os = "macos", not(test)),
    expect(dead_code, reason = "macOS has no firewall")
)]
mod activity;
mod backup;
#[cfg_attr(
    target_os = "macos",
    expect(dead_code, reason = "macOS has no firewall")
)]
mod cli;
#[cfg_attr(
    target_os = "macos",
    expect(dead_code, reason = "macOS has no firewall")
)]
mod control;
mod desktop;
mod device;
#[cfg_attr(
    target_os = "macos",
    expect(dead_code, reason = "macOS has no firewall")
)]
mod rules;
mod tailscaled;

#[cfg(target_os = "linux")]
mod apps;
#[cfg(any(windows, target_os = "macos"))]
mod commands;
#[cfg(target_os = "linux")]
mod daemon;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(windows, target_os = "macos"))]
mod log;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "linux")]
mod netlink;
#[cfg(any(windows, target_os = "macos"))]
mod network;
#[cfg(target_os = "linux")]
mod packet;
#[cfg(any(windows, all(test, not(target_os = "macos"))))]
mod plan;
#[cfg(any(windows, target_os = "macos", test))]
mod router;
#[cfg(target_os = "linux")]
mod ruleset;
#[cfg(not(target_os = "macos"))]
mod state;
#[cfg(target_os = "linux")]
mod system;
#[cfg(any(windows, target_os = "macos", test))]
mod trusted;
#[cfg(any(target_os = "linux", all(test, not(target_os = "macos"))))]
mod verdict;
#[cfg(any(windows, test))]
mod versioned;
#[cfg(windows)]
mod windows;

use std::process::ExitCode;

#[cfg(target_os = "linux")]
use crate::linux as platform;
#[cfg(target_os = "macos")]
use crate::macos as platform;
#[cfg(windows)]
use crate::windows as platform;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match platform::run(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            cli::complain(&format!("ztnet: {error}"));
            ExitCode::FAILURE
        }
    }
}
