//! `ztnet-firewalld`: the ZTNET firewall helper for Linux (ADR-003, `docs/firewall.md`). One
//! binary: `daemon` is the root service, every other command talks to it over the local API
//! and is what `ztnet firewall` runs. `desktop` answers the desktop app for the network
//! (`docs/desktop.md`). `backup` and `restore` are `ztnet backup` and
//! `ztnet restore`.

mod activity;
mod apps;
mod backup;
mod control;
mod daemon;
mod desktop;
mod netlink;
mod packet;
mod rules;
mod ruleset;
mod system;
mod tailscaled;

use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::time::Duration;

use crate::activity::Entry;
use crate::control::{Changed, Request, Status};
use crate::rules::{AppRule, Mode, Rules};

const USAGE: &str = "\
Usage: ztnet firewall <command>

Per-app firewall rules on this machine. Apps without a rule are allowed.

  status                         Whether the rules are enforced, and a change waiting for confirmation
  on | off                       Enforce the rules, or keep them without enforcing any
  list                           The rules, as the JSON rule document
  allow <app> [--skip-exit]      Allow Everything for the app
  block <app>                    Block Everything for the app
  limit <app> <site>... [--skip-exit]
                                 Only These Sites: domain names (subdomains included) and CIDRs
  reset <app>                    Remove the app's rule, so it is allowed again
  set <file|->                   Replace all rules with a rule document
  confirm                        Keep a change made from a remote session (SSH); without it the
                                 previous rules come back after 60 seconds
  activity                       Blocked attempts, most recent first
  run <app> -- <command>...      Start a command as <app>, so the app's rule applies to it

<app> is a desktop application ID (the .desktop file name without the suffix, such as
org.mozilla.firefox) or an absolute executable path. --skip-exit sends the app's internet
traffic outside the exit node.

Only root and members of the ztnet group can change rules.";

fn say(text: &str) {
    let _ = writeln!(std::io::stdout(), "{text}");
}

fn complain(text: &str) {
    let _ = writeln!(std::io::stderr(), "{text}");
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let command = arguments.first().map(String::as_str);
    let mut name = "ztnet firewall";
    let result = if command == Some("daemon") {
        tracing_subscriber::fmt()
            .with_writer(std::io::stderr)
            .without_time()
            .with_max_level(tracing::Level::INFO)
            .init();
        daemon_options(&arguments[1..]).and_then(daemon::run)
    } else if command == Some("desktop") {
        name = "ztnet-firewalld desktop";
        desktop::run()
    } else if matches!(command, Some("backup" | "restore")) {
        name = "ztnet";
        backup::run(&arguments)
    } else {
        client(&arguments)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            complain(&format!("{name}: {error}"));
            ExitCode::FAILURE
        }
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
            "--rules" => options.rules = PathBuf::from(value()?),
            "--state" => options.state = PathBuf::from(value()?),
            "--socket" => options.socket = PathBuf::from(value()?),
            "--group" => options.group = value()?,
            "--confirm-seconds" => {
                let seconds = value()?
                    .parse()
                    .map_err(|_| "--confirm-seconds needs a number".to_string())?;
                options.confirm = Duration::from_secs(seconds);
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

fn client(arguments: &[String]) -> Result<(), String> {
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let skip_exit = words.contains(&"--skip-exit");
    let plain: Vec<&str> = words
        .iter()
        .copied()
        .filter(|word| *word != "--skip-exit")
        .collect();
    let rule = |app: &str, mode, sites: &[&str]| AppRule {
        app: app.to_string(),
        mode,
        sites: sites.iter().map(ToString::to_string).collect(),
        networks: None,
        skip_exit,
    };
    let request = match plain.as_slice() {
        [] | ["help" | "--help" | "-h"] => {
            say(USAGE);
            return Ok(());
        }
        ["run", app, "--", command @ ..] if !command.is_empty() => return run_as(app, command),
        ["status"] => Request::Status,
        ["on"] => Request::Switch { on: true },
        ["off"] => Request::Switch { on: false },
        ["list"] => Request::Rules,
        ["activity"] => Request::Activity,
        ["confirm"] => Request::Confirm,
        ["allow", app] => Request::Put {
            rule: rule(app, Mode::Allow, &[]),
        },
        ["block", app] => Request::Put {
            rule: rule(app, Mode::Block, &[]),
        },
        ["limit", app, sites @ ..] if !sites.is_empty() => Request::Put {
            rule: rule(app, Mode::Limit, sites),
        },
        ["reset", app] => Request::Remove {
            app: app.to_string(),
        },
        ["set", source] => Request::Replace {
            rules: read_document(source)?,
        },
        _ => return Err(format!("unknown command: {}\n\n{USAGE}", words.join(" "))),
    };
    let result = control::call(&socket(), &request)?;
    match request {
        Request::Status => {
            show_status(serde_json::from_value(result).map_err(|error| error.to_string())?)
        }
        Request::Rules => say(&serde_json::to_string_pretty(&result).unwrap_or_default()),
        Request::Activity => {
            let entries: control::Activity =
                serde_json::from_value(result).map_err(|error| error.to_string())?;
            show_activity(&entries);
        }
        _ => {
            let changed: Changed =
                serde_json::from_value(result).map_err(|error| error.to_string())?;
            match changed.pending {
                Some(seconds) => say(&format!(
                    "Applied from a remote session. Run `ztnet firewall confirm` within {seconds} seconds, or the previous rules come back."
                )),
                None => say("Applied."),
            }
        }
    }
    Ok(())
}

fn read_document(source: &str) -> Result<Rules, String> {
    let mut text = String::new();
    if source == "-" {
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|error| error.to_string())?;
    } else {
        text = std::fs::read_to_string(source).map_err(|error| format!("{source}: {error}"))?;
    }
    serde_json::from_str(&text).map_err(|error| format!("{source}: {error}"))
}

fn show_status(status: Status) {
    say(match (status.on, status.enforcing) {
        (false, _) => "Firewall: off",
        (true, true) => "Firewall: enforcing",
        (true, false) => "Firewall: not loaded",
    });
    say(&format!("Apps with rules: {}", status.apps));
    if let Some(seconds) = status.pending {
        say(&format!(
            "A remote change waits for `ztnet firewall confirm`: {seconds} seconds left"
        ));
    }
}

fn show_activity(entries: &[Entry]) {
    if entries.is_empty() {
        say("No blocked attempts in the last 7 days.");
    }
    for entry in entries {
        let destination = match &entry.domain {
            Some(domain) => format!("{} ({domain})", entry.destination),
            None => entry.destination.to_string(),
        };
        let repeats = if entry.count > 1 {
            format!("  x{}", entry.count)
        } else {
            String::new()
        };
        say(&format!(
            "{}  {}  {destination}  {}{repeats}",
            timestamp(entry.last),
            entry.app,
            entry.reason.describe()
        ));
    }
}

/// Unix seconds as `YYYY-MM-DD HH:MM:SS UTC`.
fn timestamp(seconds: u64) -> String {
    let days = i64::try_from(seconds / 86_400).unwrap_or(0);
    let time = seconds % 86_400;
    // Howard Hinnant's civil-from-days.
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        time / 3600,
        time % 3600 / 60,
        time % 60
    )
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
    let error = Command::new("systemd-run")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_timestamps() {
        assert_eq!(timestamp(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(timestamp(1_798_675_200 + 3_661), "2026-12-31 01:01:01 UTC");
        assert_eq!(timestamp(951_782_400), "2000-02-29 00:00:00 UTC");
    }
}
