//! The connect switch and the trusted networks (ADR-008) on Windows and macOS, as the `ztnet`
//! command decides them on Linux.

use std::fs;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use serde_json::Value;

use crate::backup::{self, Home, Trusted, TrustedFiles, TrustedNetwork};
use crate::control::Request;
use crate::desktop::{backend_state, note, preference, stay_connected};
use crate::device::{Device, Here};
use crate::router::pin;
use crate::tailscaled::local_api;
use crate::trusted::{Action, Event, Memory, step};

const STATE: &str = "trusted-state";
/// A change of networks comes as several events.
const SETTLED: Duration = Duration::from_secs(2);
/// When a check of the trusted network failed, such as before anyone signed in.
const RETRY: Duration = Duration::from_mins(1);

/// The network this computer is on, outside the tunnel.
pub struct Attached {
    /// Empty on a wired network, and where the system does not tell.
    pub ssid: String,
    /// The router's page, `host:port`.
    pub router: Option<String>,
}

/// What Windows and macOS each do their own way. Everything else about a `Device` is the same.
pub trait System {
    fn firewall(&self, request: Request) -> Result<Value, String>;

    /// Talks to tailscaled as the person who asked, where it matters who that is.
    fn as_member<T>(&self, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        work()
    }

    fn disconnect(&self) -> Result<(), String>;

    /// None without a network.
    fn attached() -> Option<Attached>;
}

impl<S: System> Device for S {
    fn firewall(&self, request: Request) -> Result<Value, String> {
        System::firewall(self, request)
    }

    fn as_member<T>(&self, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        System::as_member(self, work)
    }

    fn connect(&self, on: bool) -> Result<(), String> {
        let _lock = backup::lock()?;
        let files = TrustedFiles::new();
        let trusted = files.read()?;
        let switch = || {
            if on {
                stay_connected().map(|_| ())
            } else {
                self.disconnect()
            }
        };
        let name = if on { "on" } else { "off" };
        // The switch is not about the exit node.
        if trusted.home == Home::Exit {
            switch()?;
            return note(name, "");
        }
        let memory = remembered(&files)?;
        switch()?;
        let next = if on {
            step(&memory, Event::On, &current::<S>(&trusted)).0
        } else {
            step(&memory, Event::Off, "").0
        };
        note(name, if on { &next.anyway } else { &memory.paused })?;
        remember(&files, &next)
    }

    fn here(&self) -> Result<Option<Here>, String> {
        let Some(Attached { ssid, router }) = S::attached() else {
            return Ok(None);
        };
        let trusted = match current::<S>(&TrustedFiles::new().read()?) {
            name if name == "-" => String::new(),
            name => name,
        };
        Ok(Some(Here {
            ssid,
            pin: router.as_deref().map(pin).unwrap_or_default(),
            check: router.unwrap_or_default(),
            trusted,
        }))
    }

    fn trust(&self, name: &str, any: bool, check: Option<&str>) -> Result<(), String> {
        if name.is_empty() || name == "-" || name.chars().any(char::is_control) {
            return Err(format!("the name {name:?} is not allowed"));
        }
        let attached = S::attached().ok_or("this computer has no network to trust")?;
        let check = match check {
            Some(check) if backup::valid_check(check) => check.to_string(),
            Some(_) => return Err("the check must be host:port".into()),
            None => attached
                .router
                .ok_or("this network has no router to check")?,
        };
        let ssid = if any { String::new() } else { attached.ssid };
        if ssid.chars().any(char::is_control) {
            return Err("the Wi-Fi name has characters that are not allowed".into());
        }
        let pin = pin(&check);
        if pin.is_empty() {
            return Err(format!(
                "the router check {check} does not answer with TLS on this network"
            ));
        }
        change(self, |trusted| {
            trusted.networks.retain(|network| network.name != name);
            trusted.networks.push(TrustedNetwork {
                name: name.into(),
                ssid,
                check,
                pin,
            });
            Ok(())
        })
    }

    fn distrust(&self, name: &str) -> Result<(), String> {
        change(self, |trusted| {
            let before = trusted.networks.len();
            trusted.networks.retain(|network| network.name != name);
            if trusted.networks.len() == before {
                return Err(format!("{name} is not a trusted network"));
            }
            Ok(())
        })
    }

    fn pause_on_trusted(&self, on: bool) -> Result<(), String> {
        change(self, |trusted| {
            trusted.enabled = on;
            Ok(())
        })
    }

    fn at_home(&self, home: Home) -> Result<(), String> {
        change(self, |trusted| {
            let paused = !remembered(&TrustedFiles::new())?.paused.is_empty();
            if paused && trusted.home != home {
                return Err("change what happens at home after leaving the trusted network, or after Connect Anyway".into());
            }
            trusted.home = home;
            Ok(())
        })
    }

    fn check(&self) -> Result<(), String> {
        let _lock = backup::lock()?;
        let files = TrustedFiles::new();
        let trusted = files.read()?;
        let memory = remembered(&files)?;
        let exit_only = trusted.home == Home::Exit;
        let running = tunnel_running(exit_only);
        // Nothing to pause or resume: no router check.
        if memory == Memory::default() && !(running && trusted.enabled) {
            return Ok(());
        }
        let current = current::<S>(&trusted);
        let event = Event::Network {
            enabled: trusted.enabled,
            running,
        };
        let (next, action) = step(&memory, event, &current);
        let on = match action {
            Action::Nothing => return remember(&files, &next),
            Action::Down => false,
            Action::Up => true,
        };
        let (change, network) = match (exit_only, on) {
            (true, true) => ("exit-on", &memory.paused),
            (true, false) => ("exit-off", &current),
            (false, true) => ("resumed", &memory.paused),
            (false, false) => ("paused", &current),
        };
        if exit_only {
            // Tailscale remembers the exit node it turns off and turns that one on again.
            let endpoint = format!("set-use-exit-node-enabled?enabled={on}");
            local_api("POST", &endpoint, None)?;
        } else if on {
            preference("WantRunning", true.into())?;
        } else {
            self.disconnect()?;
        }
        remember(&files, &next)?;
        tracing::info!(change, "trusted.changed");
        note(change, network)
    }
}

fn change(
    device: &impl Device,
    change: impl FnOnce(&mut Trusted) -> Result<(), String>,
) -> Result<(), String> {
    {
        let _lock = backup::lock()?;
        let files = TrustedFiles::new();
        let mut trusted = files.read()?;
        change(&mut trusted)?;
        files.write(&trusted)?;
    }
    device.check()
}

/// Pauses and resumes as the networks change, until nothing tells about changes any more.
pub fn follow(device: &impl Device, changes: &Receiver<()>) {
    let mut failed = false;
    loop {
        let change = if failed {
            changes.recv_timeout(RETRY)
        } else {
            changes.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        if change == Err(RecvTimeoutError::Disconnected) {
            return;
        }
        while changes.recv_timeout(SETTLED).is_ok() {}
        let checked = device.check();
        if let Err(error) = &checked {
            tracing::warn!(%error, "trusted.check_failed");
        }
        failed = checked.is_err();
    }
}

/// Whether the tunnel runs and, where only that turns off at home, uses an exit node.
fn tunnel_running(exit_only: bool) -> bool {
    local_api("GET", "status", None).is_ok_and(|status| {
        matches!(backend_state(&status), "Running" | "Starting")
            && (!exit_only || !status["ExitNodeStatus"].is_null())
    })
}

/// The trusted network this computer is on, `-` for another one, empty without one.
fn current<S: System>(trusted: &Trusted) -> String {
    let Some(Attached { ssid, .. }) = S::attached() else {
        return String::new();
    };
    let mut answers: Vec<(&str, String)> = Vec::new();
    for network in &trusted.networks {
        if !network.ssid.is_empty() && !ssid.is_empty() && network.ssid != ssid {
            continue;
        }
        let known = answers.iter().find(|(check, _)| *check == network.check);
        let answered = match known {
            Some((_, pin)) => pin.clone(),
            None => {
                let answer = pin(&network.check);
                answers.push((&network.check, answer.clone()));
                answer
            }
        };
        if !answered.is_empty() && answered == network.pin {
            return network.name.clone();
        }
    }
    "-".into()
}

fn remembered(files: &TrustedFiles) -> Result<Memory, String> {
    let text = backup::read_or_empty(&files.path(STATE))?;
    let value = |name: &str| {
        let line = text.lines().find_map(|line| line.strip_prefix(name));
        line.unwrap_or_default().to_string()
    };
    Ok(Memory {
        paused: value("paused="),
        anyway: value("anyway="),
    })
}

fn remember(files: &TrustedFiles, memory: &Memory) -> Result<(), String> {
    let path = files.path(STATE);
    let temporary = path.with_extension("tmp");
    let text = format!("paused={}\nanyway={}\n", memory.paused, memory.anyway);
    fs::write(&temporary, text)
        .and_then(|()| fs::rename(&temporary, &path))
        .map_err(|error| format!("{}: {error}", path.display()))
}
