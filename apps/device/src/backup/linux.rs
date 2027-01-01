//! The terminal owns a versioned trial until the user resolves it.
pub mod desktop;

use std::io::{self, IsTerminal, Write};
use std::os::fd::AsFd;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::sys::termios::{FlushArg, tcflush};
use serde_json::Value;

use crate::backup::{
    self, Backup, FORMAT, Plan, Tailscaled, TrustedFiles, VERSIONED_FIREWALL_BACKUP,
};
use crate::cli::{say, timestamp};
use crate::device::Device;
use crate::palladium::{self, Source, restore::Import};

pub fn run(words: &[&str], device: &impl Device) -> Result<(), String> {
    let (source, yes, preview) = match words {
        ["backup", target] => return backup::save(target, &backup::document(device)?),
        ["restore", "--preview", source] if !matches!(*source, "--yes" | "--preview") => {
            (*source, false, true)
        }
        ["restore", rest @ ..] if rest.contains(&"--preview") => {
            return Err("Usage: ztnet restore --preview <file|->".into());
        }
        _ => {
            let (source, yes) = backup::restore_args(words)?;
            (source, yes, false)
        }
    };
    let text = backup::read_source(source)?;
    let (wanted, import) =
        archive(&text).map_err(|error| format!("{source}: it cannot be restored: {error}"))?;
    let firewall = if let Some(import) = import {
        match palladium::discover()? {
            Some(Source::Versioned(current)) => {
                let mode = if preview {
                    Mode::Preview
                } else if yes || source == "-" {
                    Mode::Unattended
                } else {
                    Mode::Interactive
                };
                return versioned(wanted, current.review(import)?, mode);
            }
            _ if wanted.version == VERSIONED_FIREWALL_BACKUP => {
                return Err("This backup requires a running versioned Palladium service.".into());
            }
            Some(Source::Legacy(rules)) => Some(rules),
            None => None,
        }
    } else {
        None
    };
    let plan = Plan::prepare(wanted, firewall)?;
    if preview {
        backup::show_preview(&plan.preview, "The saved settings match the backup.");
    } else {
        backup::restore(source, yes, &plan.preview, || plan.apply(device))?;
        if std::env::var_os("ZTNET_TRUSTED_CHECK").is_some() {
            device.check()?;
        }
    }
    Ok(())
}

enum Mode {
    Preview,
    Interactive,
    Unattended,
}

fn versioned(wanted: Backup, review: palladium::restore::Review, mode: Mode) -> Result<(), String> {
    let mut plan = Plan::prepare(wanted, Some(review.saved_apps()))?;
    plan.preview.changes.extend(review.container_changes());
    if review.changed() && plan.preview.changes.is_empty() {
        plan.preview
            .changes
            .push("Reorder saved application rules.".into());
    }
    let mixed = plan.now.trusted != plan.wanted.trusted || plan.now.network != plan.wanted.network;
    if matches!(mode, Mode::Preview) {
        backup::show_preview(&plan.preview, "The saved settings match the backup.");
        if mixed {
            say("Restore requires matching network and trusted settings.");
        }
        return Ok(());
    }
    if mixed {
        return Err("Restore network and trusted settings separately before replacing versioned firewall rules.".into());
    }
    if !review.changed() {
        say("This device already matches the backup.");
        return Ok(());
    }
    if !matches!(mode, Mode::Interactive)
        || !io::stdin().is_terminal()
        || !io::stderr().is_terminal()
    {
        return Err(
            "Use a terminal and a backup file without --yes to confirm versioned firewall rules."
                .into(),
        );
    }
    let mut output = io::stderr().lock();
    for change in plan.preview.changes {
        writeln!(output, "  {change}").map_err(|error| error.to_string())?;
    }
    drop(output);
    if !ask(
        "Replace saved firewall rules? A local console saves immediately. Type yes to proceed.",
        None,
        b"yes\n",
    )? {
        return Err("nothing was changed".into());
    }
    let guard = backup::lock()?;
    let latest: Backup = backup::current(&TrustedFiles::new(), &Tailscaled::read()?, None)?;
    if latest.trusted != plan.now.trusted || latest.network != plan.now.network {
        return Err("The network settings changed. Review the backup again.".into());
    }
    review.apply(guard, keep)?;
    say("Firewall rules restored.");
    Ok(())
}

fn archive(text: &str) -> Result<(Backup, Option<Import>), String> {
    let mut value: Value =
        serde_json::from_str(text).map_err(|error| format!("not JSON: {error}"))?;
    if value["format"] == FORMAT && value["version"] == VERSIONED_FIREWALL_BACKUP {
        let saved = backup::versioned(text, &value)?;
        let import = Import::new(
            saved.firewall.ok_or("missing firewall")?,
            value["firewall"].take(),
        );
        let wanted = Backup {
            format: saved.format,
            version: saved.version,
            platform: saved.platform,
            created: saved.created,
            firewall: Some(import.apps()),
            trusted: saved.trusted,
            network: saved.network,
        };
        return Ok((wanted, Some(import)));
    }
    let wanted = backup::parse(text)?;
    let import = wanted.firewall.as_ref().map(Import::legacy);
    Ok((wanted, import))
}

fn keep(deadline: &str, effective: bool) -> Result<bool, String> {
    // Palladium timestamps are UTC seconds, at most 60 seconds ahead.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?;
    let until = (now.as_secs() + 1..=now.as_secs() + 60)
        .find(|seconds| {
            let date = timestamp(*seconds);
            date.strip_suffix(" UTC")
                .is_some_and(|date| format!("{}Z", date.replace(' ', "T")) == deadline)
        })
        .ok_or("Invalid or expired confirmation deadline.")?;
    let state = if effective {
        "Application policy is on trial."
    } else {
        "The saved rules are pending."
    };
    ask(
        &format!(
            "{state} Keep these firewall rules? Type keep before {deadline} to confirm, or press Enter to roll back."
        ),
        Some(Duration::from_secs(until) - now),
        b"keep\n",
    )
}

fn ask(question: &str, timeout: Option<Duration>, affirmative: &[u8]) -> Result<bool, String> {
    let input = io::stdin();
    let start = Instant::now();
    // Discard any answer entered before the trial started.
    tcflush(&input, FlushArg::TCIFLUSH).map_err(|error| error.to_string())?;
    writeln!(io::stderr(), "{question}").map_err(|error| error.to_string())?;
    let mut terminal = [PollFd::new(input.as_fd(), PollFlags::POLLIN)];
    let wait = timeout.map(|limit| {
        PollTimeout::try_from(limit.saturating_sub(start.elapsed())).unwrap_or(PollTimeout::ZERO)
    });
    if poll(&mut terminal, wait).map_err(|error| error.to_string())? == 0
        || terminal[0].revents() != Some(PollFlags::POLLIN)
    {
        return Ok(false);
    }
    let mut line = [0; 16];
    let length = nix::unistd::read(&input, &mut line).map_err(|error| error.to_string())?;
    Ok(line[..length] == *affirmative && timeout.is_none_or(|limit| start.elapsed() < limit))
}
