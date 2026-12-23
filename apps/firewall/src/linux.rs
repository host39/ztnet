//! `ztnet-firewalld`'s commands: `daemon` is the root service, `desktop` answers the desktop app
//! for the network, `backup` and `restore` are `ztnet backup` and `ztnet restore`, and every other
//! command is what `ztnet firewall` runs.

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, fchown};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{self, Stdio};
use std::time::Duration;

use serde_json::Value;

use crate::backup::{self, Home, Plan};
use crate::control::{self, MAX_REQUEST, Request, Response};
use crate::device::{Device, Here};
use crate::{apps, cli, daemon, desktop};

pub const PLATFORM: &str = "linux";

pub fn run(arguments: &[String]) -> Result<(), String> {
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["daemon", ..] => {
            tracing_subscriber::fmt()
                .with_writer(io::stderr)
                .without_time()
                .with_max_level(tracing::Level::INFO)
                .init();
            daemon_options(&arguments[1..]).and_then(daemon::run)
        }
        ["desktop"] => desktop(),
        ["backup" | "restore", ..] => {
            if !nix::unistd::Uid::effective().is_root() {
                return Err("run as root".into());
            }
            let document = || backup::document(&Command);
            backup::run(arguments, document, |text| {
                let plan = Plan::new(text, &Command)?;
                let preview = plan.preview.clone();
                Ok((preview, move || plan.apply(&Command)))
            })
        }
        ["run", app, "--", command @ ..] if !command.is_empty() => run_as(app, command),
        _ => cli::firewall(arguments, firewall),
    }
}

fn daemon_options(arguments: &[String]) -> Result<daemon::Options, String> {
    let mut options = daemon::Options::default();
    let mut iterator = arguments.iter();
    while let Some(flag) = iterator.next() {
        let mut value = || {
            iterator
                .next()
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag.as_str() {
            "--rules" => options.firewall.rules = PathBuf::from(value()?),
            "--state" => options.firewall.state = PathBuf::from(value()?),
            "--socket" => options.socket = PathBuf::from(value()?),
            "--group" => options.group = value()?,
            "--confirm-seconds" => {
                let seconds = value()?
                    .parse()
                    .map_err(|_| "--confirm-seconds needs a number".to_string())?;
                options.firewall.confirm = Duration::from_secs(seconds);
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(options)
}

fn socket() -> PathBuf {
    std::env::var_os("ZTNET_FIREWALL_SOCKET")
        .map_or_else(|| daemon::Options::default().socket, PathBuf::from)
}

fn firewall(request: &Request) -> Result<Value, String> {
    let socket = socket();
    let stream = UnixStream::connect(&socket).map_err(|error| match error.kind() {
        io::ErrorKind::PermissionDenied => {
            format!("cannot reach the firewall helper at {}: only root and the ztnet group may change rules", socket.display())
        }
        _ => format!("cannot reach the firewall helper at {}: {error}", socket.display()),
    })?;
    control::call(&stream, request)
}

/// Where the `ztnet` command (`apps/linux/ztnet`) keeps its files.
pub fn state_directory() -> PathBuf {
    std::env::var_os("ZTNET_STATE_DIR")
        .map_or_else(|| PathBuf::from("/var/lib/ztnet"), PathBuf::from)
}

pub fn lock_file() -> PathBuf {
    PathBuf::from("/run/ztnet-trusted.lock")
}

pub fn tailscaled(patience: Duration) -> io::Result<UnixStream> {
    let path = std::env::var_os("ZTNET_TAILSCALED_SOCKET").map_or_else(
        || PathBuf::from("/var/run/tailscale/tailscaled.sock"),
        PathBuf::from,
    );
    let stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(patience))?;
    Ok(stream)
}

/// Creates a file for its owner alone: the person who ran sudo. A new file only, so root follows
/// no link and overwrites nothing.
pub fn create_private(path: &str) -> io::Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    let id = |name| {
        std::env::var(name)
            .ok()
            .and_then(|id| id.parse::<u32>().ok())
    };
    if let (Some(user), Some(group)) = (id("SUDO_UID"), id("SUDO_GID")) {
        fchown(&file, Some(user), Some(group))?;
    }
    Ok(file)
}

/// `ztnet-firewalld desktop`: systemd starts one for each connection to
/// `/run/ztnet-desktop.sock`, which only root and the `ztnet` group can open. Standard input and
/// output are the connection: one JSON request per line, one JSON response per line.
fn desktop() -> Result<(), String> {
    let mut input = BufReader::new(io::stdin().lock());
    let mut output = io::stdout().lock();
    loop {
        let mut line = String::new();
        let read = (&mut input)
            .take(MAX_REQUEST)
            .read_line(&mut line)
            .map_err(|error| error.to_string())?;
        if read == 0 {
            return Ok(());
        }
        let result = serde_json::from_str(&line)
            .map_err(|error| format!("unreadable request: {error}"))
            .and_then(|request| desktop::handle(request, &Command));
        let response = match result {
            Ok(value) => Response::success(value),
            Err(error) => Response::failure(error),
        };
        let mut answer = serde_json::to_vec(&response).map_err(|error| error.to_string())?;
        answer.push(b'\n');
        output
            .write_all(&answer)
            .and_then(|()| output.flush())
            .map_err(|error| error.to_string())?;
    }
}

/// This device through the `ztnet` command, which owns the connect switch and the trusted
/// networks.
struct Command;

impl Device for Command {
    fn firewall(&self, request: Request) -> Result<Value, String> {
        firewall(&request)
    }

    fn connect(&self, on: bool) -> Result<(), String> {
        ztnet(&[if on { "up" } else { "down" }]).map(drop)
    }

    fn here(&self) -> Result<Option<Here>, String> {
        let answer = ztnet(&["trusted", "here"])?;
        let mut fields = answer.trim_end_matches('\n').split('\t');
        let mut next = || fields.next().unwrap_or_default().to_string();
        let here = Here {
            ssid: next(),
            check: next(),
            pin: next(),
            trusted: next(),
        };
        Ok(match here.trusted.as_str() {
            "" => None,
            "-" => Some(Here {
                trusted: String::new(),
                ..here
            }),
            _ => Some(here),
        })
    }

    fn trust(&self, name: &str, any: bool, check: Option<&str>) -> Result<(), String> {
        // The name is an argument of its own, but must not read as an option.
        if name.starts_with('-') {
            return Err("the name cannot start with a dash".into());
        }
        let mut arguments = vec!["trusted", "add", name];
        if any {
            arguments.push("--any-ssid");
        }
        if let Some(check) = check {
            arguments.extend(["--check", check]);
        }
        ztnet(&arguments).map(drop)
    }

    fn distrust(&self, name: &str) -> Result<(), String> {
        ztnet(&["trusted", "remove", name]).map(drop)
    }

    fn pause_on_trusted(&self, on: bool) -> Result<(), String> {
        ztnet(&["trusted", if on { "on" } else { "off" }]).map(drop)
    }

    fn at_home(&self, home: Home) -> Result<(), String> {
        let word = match home {
            Home::Pause => "pause",
            Home::Exit => "exit",
        };
        ztnet(&["trusted", "home", word]).map(drop)
    }

    fn check(&self) -> Result<(), String> {
        ztnet(&["trusted", "check"]).map(drop)
    }
}

/// Runs the `ztnet` command and returns what it printed.
fn ztnet(arguments: &[&str]) -> Result<String, String> {
    let program = std::env::var_os("ZTNET_COMMAND").unwrap_or_else(|| "/usr/bin/ztnet".into());
    let output = process::Command::new(program)
        .args(arguments)
        // Standard input and output are the app's connection.
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cannot run ztnet: {error}"))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let error = String::from_utf8_lossy(&output.stderr);
    let last = error.lines().last().unwrap_or("ztnet failed");
    Err(last.strip_prefix("ztnet: ").unwrap_or(last).into())
}

/// Starts a command in its own scope under the user's `app.slice`, named the way desktop
/// launchers name apps, so the helper reads `app` as its application ID.
fn run_as(app: &str, command: &[&str]) -> Result<(), String> {
    if app.is_empty() {
        return Err("the app name is empty".into());
    }
    let unit = format!(
        "app-ztnet-{}-{}.scope",
        apps::escape(app),
        std::process::id()
    );
    let error = process::Command::new("systemd-run")
        .args([
            "--user",
            "--scope",
            "--collect",
            "--quiet",
            "--unit",
            &unit,
            "--",
        ])
        .args(command)
        .exec();
    Err(format!("cannot run systemd-run: {error}"))
}
