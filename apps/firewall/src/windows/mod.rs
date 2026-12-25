//! ZTNET on Windows (ADR-009, `docs/windows.md`): one program. `service` is what Windows runs;
//! every other command talks to it over its pipes, except those of the installer.

mod filters;
mod member;
mod programs;
mod service;

use std::fs::{File, OpenOptions};
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use ztnet_windows::{Engine, FIREWALL_PIPE, Lifetime, NETWORK_PIPE, Stream, connect};

use crate::cli::{self, say};
use crate::desktop::Request;
use crate::{commands, control};

pub const PLATFORM: &str = "windows";

/// Longer than anything the service does; joining and resuming wait for tailscaled.
const PATIENCE: Duration = Duration::from_secs(60);
const TAILSCALED: &str = r"\\.\pipe\ProtectedPrefix\Administrators\Tailscale\tailscaled";

const USAGE: &str = "\
Usage: ztnet firewall <command>         Per-app firewall rules (see `ztnet firewall help`)
       ztnet backup <file|->            Save this computer's configuration to a new file
       ztnet restore [--yes] <file|->   Replace the configuration with a saved one
       ztnet up | down                  The on/off switch
       ztnet trusted [list | add <name> [--any-ssid] [--check <host:port>]
                     | remove <name> | on | off | home <pause|exit>]
       ztnet install                    Install or update the service (as administrator)
       ztnet stop                       Stop the service; the rules stay in force
       ztnet uninstall [--purge]        Remove the service and every filter; --purge also removes
                                        the rules and settings

`ztnet up` and `ztnet down` are the on/off switch, and only you turn it: off stays off on every
network. While Pause At Home is on (`trusted on`), ZTNET pauses on a trusted network and resumes
on leaving; with it off (`trusted off`) it stays connected there too. `trusted add` trusts the
current network: its Wi-Fi name (unless --any-ssid) and the router check, the TLS key at the
gateway's port 443 unless --check. `home exit` keeps the network on at home and only turns the
exit node off there. The network needs the official Tailscale app; the firewall works without it.";

pub fn run(arguments: &[String]) -> Result<(), String> {
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] | ["help" | "--help" | "-h"] => {
            say(USAGE);
            Ok(())
        }
        ["firewall", ..] => cli::firewall(&arguments[1..], |request| call(FIREWALL_PIPE, request)),
        ["service"] => ztnet_windows::run(service::SERVICE),
        ["install"] => install(),
        ["stop"] => ztnet_windows::stop(&service::SERVICE),
        ["uninstall"] => uninstall(false),
        ["uninstall", "--purge"] => uninstall(true),
        _ => commands::run(arguments, ask)
            .unwrap_or_else(|| Err(format!("unknown command: {}\n\n{USAGE}", words.join(" ")))),
    }
}

fn call(pipe: &str, request: &impl Serialize) -> Result<Value, String> {
    let stream = connect(pipe, PATIENCE).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => "ZTNET's service is not running on this computer".to_string(),
        io::ErrorKind::PermissionDenied => {
            "only people signed in at this computer may use ZTNET's service".to_string()
        }
        _ => format!("cannot reach ZTNET's service: {error}"),
    })?;
    control::call(stream, request)
}

fn ask(request: Request) -> Result<Value, String> {
    call(NETWORK_PIPE, &request)
}

fn install() -> Result<(), String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    ztnet_windows::stop(&service::SERVICE)?;
    ztnet_windows::install(&service::SERVICE, &program, &["service"])
}

fn uninstall(purge: bool) -> Result<(), String> {
    // The filters go also when the service does not.
    let service = ztnet_windows::uninstall(&service::SERVICE)
        .map_err(|error| format!("cannot remove the service: {error}"));
    let filters = Engine::open(Lifetime::Persistent)
        .and_then(|engine| engine.remove())
        .map_err(|error| format!("cannot remove the filters: {error}"));
    let left: Vec<String> = [service, filters]
        .into_iter()
        .filter_map(Result::err)
        .collect();
    if !left.is_empty() {
        return Err(left.join("; "));
    }
    let directory = state_directory();
    // Not a failure: ZTNET's service and filters are gone, and the uninstaller goes on.
    if purge
        && directory.exists()
        && let Err(error) = std::fs::remove_dir_all(&directory)
    {
        say(&format!("kept {}: {error}", directory.display()));
    }
    Ok(())
}

/// The rules, the settings, Activity and the service's own log.
pub fn state_directory() -> PathBuf {
    std::env::var_os("ProgramData")
        .map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from)
        .join("ZTNET")
}

pub fn lock_file() -> PathBuf {
    state_directory().join("trusted.lock")
}

/// The connection, and the header line that signs a request in: none here.
pub fn tailscaled(patience: Duration) -> io::Result<(Stream, &'static str)> {
    let stream = connect(TAILSCALED, patience).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => {
            io::Error::other("the Tailscale app is not installed or not running")
        }
        _ => error,
    })?;
    Ok((stream, ""))
}

/// A new file only, with the permissions of its folder.
pub fn create_private(path: &str) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}
