//! ZTNET desktop network tools. Windows also keeps its firewall service until the handoff.

#[cfg(any(windows, all(test, not(target_os = "macos"))))]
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

#[cfg(any(windows, target_os = "macos"))]
mod commands;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(windows, target_os = "macos"))]
mod log;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(windows, target_os = "macos"))]
mod network;
#[cfg(target_os = "linux")]
mod palladium;
#[cfg(any(windows, all(test, not(target_os = "macos"))))]
mod plan;
#[cfg(any(windows, target_os = "macos", test))]
mod router;
#[cfg(any(windows, all(test, not(target_os = "macos"))))]
#[cfg_attr(
    not(windows),
    expect(dead_code, reason = "Linux CI tests the Windows enforcement state")
)]
mod state;
#[cfg(any(windows, target_os = "macos", test))]
mod trusted;
#[cfg(all(test, not(target_os = "macos")))]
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
