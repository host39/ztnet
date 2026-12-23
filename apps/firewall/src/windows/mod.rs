//! ZTNET on Windows (ADR-009, `docs/windows.md`): one program. `service` is what Windows runs;
//! every other command talks to it over its pipes, except those of the installer.

mod filters;
mod member;
mod programs;
mod router;
mod service;

use std::fs::{File, OpenOptions};
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use ztnet_windows::{Engine, FIREWALL_PIPE, Lifetime, NETWORK_PIPE, Stream, connect};

use crate::backup::{self, Preview};
use crate::cli::{self, say};
use crate::control;
use crate::desktop::Request;

pub const PLATFORM: &str = "windows";

/// Longer than anything the service does; joining and resuming wait for tailscaled.
const PATIENCE: Duration = Duration::from_secs(60);
const TAILSCALED: &str = r"\\.\pipe\ProtectedPrefix\Administrators\Tailscale\tailscaled";

const USAGE: &str = "\
Usage: ztnet firewall <command>         Per-app firewall rules (see `ztnet firewall help`)
       ztnet backup <file|->            Save this computer's configuration to a new file
       ztnet restore [--yes] <file|->   Replace the configuration with a saved one
       ztnet up | down                  The connect switch
       ztnet trusted [list | add <name> [--any-ssid] [--check <host:port>]
                     | remove <name> | on | off | home <pause|exit>]
       ztnet install                    Install or update the service (as administrator)
       ztnet stop                       Stop the service; the rules stay in force
       ztnet uninstall [--purge]        Remove the service and every filter; --purge also removes
                                        the rules and settings

`ztnet down` stays down on every network. On a trusted network ZTNET pauses a running network
and resumes it on leaving; `ztnet up` there means Connect Anyway. `trusted add` trusts the
current network: its Wi-Fi name (unless --any-ssid) and the router check, the TLS key at the
gateway's port 443 unless --check. `home exit` keeps the network on at home and only turns the exit node off
there. The network needs the official Tailscale app; the firewall works without it.";

pub fn run(arguments: &[String]) -> Result<(), String> {
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let done = |request: Request| ask(&request).map(drop);
    match words.as_slice() {
        [] | ["help" | "--help" | "-h"] => {
            say(USAGE);
            Ok(())
        }
        ["firewall", ..] => cli::firewall(&arguments[1..], |request| call(FIREWALL_PIPE, request)),
        ["up"] => done(Request::Connect { on: true }),
        ["down"] => done(Request::Connect { on: false }),
        ["trusted"] | ["trusted", "list"] => list_trusted(),
        ["trusted", "add", name, options @ ..] => done(trust(name, options)?),
        ["trusted", "remove", name] => done(Request::Distrust {
            name: (*name).into(),
        }),
        ["trusted", "on"] => done(Request::PauseOnTrusted { on: true }),
        ["trusted", "off"] => done(Request::PauseOnTrusted { on: false }),
        ["trusted", "home", "pause"] => done(Request::AtHome { exit_only: false }),
        ["trusted", "home", "exit"] => done(Request::AtHome { exit_only: true }),
        ["backup" | "restore", ..] => backup::run(arguments, document, prepare),
        ["service"] => ztnet_windows::run(service::SERVICE),
        ["install"] => install(),
        ["stop"] => ztnet_windows::stop(&service::SERVICE),
        ["uninstall"] => uninstall(false),
        ["uninstall", "--purge"] => uninstall(true),
        _ => Err(format!("unknown command: {}\n\n{USAGE}", words.join(" "))),
    }
}

fn trust(name: &str, options: &[&str]) -> Result<Request, String> {
    let (any, check) = match options {
        [] => (false, None),
        ["--any-ssid"] => (true, None),
        ["--check", check] => (false, Some(*check)),
        ["--any-ssid", "--check", check] | ["--check", check, "--any-ssid"] => (true, Some(*check)),
        _ => return Err(format!("unknown option: {}", options.join(" "))),
    };
    Ok(Request::Trust {
        name: name.into(),
        any,
        check: check.map(String::from),
    })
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

fn ask(request: &Request) -> Result<Value, String> {
    call(NETWORK_PIPE, request)
}

fn list_trusted() -> Result<(), String> {
    let state = ask(&Request::State)?;
    let trusted = &state["trusted"];
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let either = |flag: &str, yes, no| if trusted[flag] == true { yes } else { no };
    say(&format!(
        "Pause On Trusted Networks: {}",
        either("enabled", "on", "off")
    ));
    say(&format!(
        "At home: {}",
        either("exit_only", "exit node off", "paused")
    ));
    for (name, label) in [("paused", "Paused on"), ("anyway", "Connect Anyway on")] {
        if !text(&trusted[name]).is_empty() {
            say(&format!("{label}: {}", text(&trusted[name])));
        }
    }
    for network in trusted["networks"].as_array().into_iter().flatten() {
        let ssid = match text(&network["ssid"]) {
            name if name.is_empty() => "(any)".into(),
            name => name,
        };
        say(&format!(
            "{}\tWi-Fi {ssid}\trouter check {} {}",
            text(&network["name"]),
            text(&network["check"]),
            text(&network["pin"])
        ));
    }
    Ok(())
}

fn document() -> Result<String, String> {
    match ask(&Request::Backup)? {
        Value::String(text) => Ok(text),
        _ => Err("ZTNET's service answered no backup".into()),
    }
}

type Restore = Box<dyn FnOnce() -> Result<Option<u64>, String>>;

fn prepare(backup: &str) -> Result<(Preview, Restore), String> {
    let backup = backup.to_string();
    let preview = ask(&Request::Preview {
        backup: backup.clone(),
    })?;
    let preview = serde_json::from_value(preview).map_err(|error| error.to_string())?;
    let restore = || ask(&Request::Restore { backup }).map(|answer| answer["pending"].as_u64());
    Ok((preview, Box::new(restore)))
}

fn install() -> Result<(), String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    ztnet_windows::stop(&service::SERVICE)?;
    ztnet_windows::install(&service::SERVICE, &program, &["service"])
}

fn uninstall(purge: bool) -> Result<(), String> {
    ztnet_windows::uninstall(&service::SERVICE)?;
    Engine::open(Lifetime::Persistent)
        .and_then(|engine| engine.remove())
        .map_err(|error| format!("cannot remove the filters: {error}"))?;
    let directory = state_directory();
    if purge && directory.exists() {
        std::fs::remove_dir_all(&directory)
            .map_err(|error| format!("{}: {error}", directory.display()))?;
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

pub fn tailscaled(patience: Duration) -> io::Result<Stream> {
    connect(TAILSCALED, patience).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => {
            io::Error::other("the Tailscale app is not installed or not running")
        }
        _ => error,
    })
}

/// A new file only, with the permissions of its folder.
pub fn create_private(path: &str) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}
