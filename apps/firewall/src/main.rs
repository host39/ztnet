//! ZTNET's helper on a computer (ADR-003, `docs/firewall.md`): it enforces the per-app rules and
//! answers the command line and the desktop app over a local API. On Linux it is
//! `ztnet-firewalld`, next to the `ztnet` command; on Windows it is all of `ztnet.exe`.

mod activity;
mod backup;
mod cli;
mod control;
mod desktop;
mod device;
mod rules;
mod state;
mod tailscaled;

#[cfg(target_os = "linux")]
mod apps;
#[cfg(target_os = "linux")]
mod daemon;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod netlink;
#[cfg(target_os = "linux")]
mod packet;
#[cfg(any(windows, test))]
mod plan;
#[cfg(target_os = "linux")]
mod ruleset;
#[cfg(target_os = "linux")]
mod system;
#[cfg(any(windows, test))]
mod trusted;
#[cfg(any(target_os = "linux", test))]
mod verdict;
#[cfg(windows)]
mod windows;

use std::process::ExitCode;

#[cfg(target_os = "linux")]
use crate::linux as platform;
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
