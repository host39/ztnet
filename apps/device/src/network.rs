//! The on/off switch and the trusted networks (ADR-008) on Windows and macOS, as the `ztnet`
//! command decides them on Linux.

use std::fs;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::backup::{self, Home, Trusted, TrustedFiles, TrustedNetwork};
use crate::control::Request;
use crate::desktop::{backend_state, note, preference, stay_connected, text};
use crate::device::{Device, Here};
use crate::router::pin;
use crate::tailscaled::local_api;
use crate::trusted::{Action, Event, Kind, step};

/// A change of networks comes as several events.
const SETTLED: Duration = Duration::from_secs(2);
/// A network that keeps changing is still checked after this long.
const LONGEST_SETTLE: Duration = Duration::from_secs(10);
/// How long a paused computer waits for IPv4 on a network that has only IPv6 so far.
const IPV4_WAIT: Duration = Duration::from_secs(8);
/// When a check of the trusted network failed, such as before anyone signed in.
const RETRY: Duration = Duration::from_mins(1);

/// The network this computer is on, outside the tunnel.
pub struct Attached {
    /// Empty on a wired network, and where the system does not tell.
    pub ssid: String,
    /// The router's page, `host:port`.
    pub router: Option<String>,
    /// The index of the interface to that network.
    pub interface: u32,
    /// The way to the internet is IPv6 alone.
    pub ipv6_only: bool,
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
        let files = TrustedFiles::new();
        let switched = {
            let _lock = backup::lock()?;
            // Said first: an `on` still checking its router gives way to this one.
            press(&files)
        };
        // The router check of `on` runs without the lock, so it holds up nothing; off needs none.
        let mut current_network = String::new();
        let mut lock = backup::lock()?;
        for attempt in 1.. {
            let trusted = files.read()?;
            if !on || trusted.home == Home::Exit {
                break;
            }
            let seen = network_of::<S>();
            drop(lock);
            current_network = current::<S>(&trusted, "");
            lock = backup::lock()?;
            // Turned off, or on again, meanwhile.
            if pressed(&files) != switched {
                return Ok(());
            }
            if network_of::<S>() == seen && files.read()? == trusted {
                break;
            }
            if attempt == 3 {
                return Err("the network keeps changing; try again".into());
            }
        }
        let current = current_network;
        let trusted = files.read()?;
        let name = if on { "on" } else { "off" };
        // The switch is not about the exit node.
        if trusted.home == Home::Exit {
            if on {
                stay_connected()?;
            } else {
                self.disconnect()?;
            }
            record(name, "");
            drop(lock);
            // An exit node chosen while it was off is still to go off at home.
            return if on { self.check() } else { Ok(()) };
        }
        let paused = files.paused()?;
        let event = Event {
            kind: if on { Kind::On } else { Kind::Off },
            enabled: trusted.enabled,
            running: !on || tunnel_running(false)?,
            current: &current,
        };
        let (next, action) = step(&paused, event);
        let act = || match action {
            Action::Nothing => Ok(()),
            Action::Down => self.disconnect(),
            Action::Up => stay_connected().map(drop),
        };
        // A pause is saved before the tunnel is left down, and cleared after it is back. An off
        // clears it first: left behind, leaving home would turn the network on again.
        if paused.is_empty() && next.is_empty() {
            act()?;
        } else if !next.is_empty() || !on {
            remember(&files, &next)?;
            act()?;
        } else {
            act()?;
            remember(&files, &next)?;
        }
        // Turning it on again while it is paused changes nothing.
        if !next.is_empty() && next == paused {
            return Ok(());
        }
        record(name, "");
        if !next.is_empty() {
            record("paused", &next);
        }
        Ok(())
    }

    fn here(&self) -> Result<Option<Here>, String> {
        let Some(Attached {
            ssid,
            router,
            interface,
            ..
        }) = S::attached()
        else {
            return Ok(None);
        };
        let trusted = match current::<S>(&TrustedFiles::new().read()?, "") {
            name if name == "-" => String::new(),
            name => name,
        };
        Ok(Some(Here {
            ssid,
            pin: router
                .as_deref()
                .map(|check| pin(check, interface))
                .unwrap_or_default(),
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
        let pin = pin(&check, attached.interface);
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
            let files = TrustedFiles::new();
            if trusted.home != home && !files.paused()?.is_empty() {
                // Undone the old way first; the check that follows pauses the new way.
                resume(trusted.home)?;
                remember(&files, "")?;
            }
            trusted.home = home;
            Ok(())
        })
    }

    fn check(&self) -> Result<(), String> {
        let files = TrustedFiles::new();
        let read = || Ok::<_, String>((files.read()?, files.paused()?));
        // The router check runs without the lock, so a slow network does not hold up the switch,
        // and starts again when something changed meanwhile.
        for _ in 0..3 {
            let (seen, network) = {
                let _lock = backup::lock()?;
                (read()?, network_of::<S>())
            };
            let (trusted, paused) = &seen;
            let exit_only = trusted.home == Home::Exit;
            // Not reachable counts as not running.
            let running = tunnel_running(exit_only).unwrap_or_default();
            // Nothing to pause or resume: no router check.
            if paused.is_empty() && !(running && trusted.enabled) {
                return Ok(());
            }
            let current = current::<S>(trusted, paused);
            let _lock = backup::lock()?;
            if read()? != seen || network_of::<S>() != network {
                continue;
            }
            let event = Event {
                kind: Kind::Network,
                enabled: trusted.enabled,
                running: tunnel_running(exit_only).unwrap_or_default(),
                current: &current,
            };
            let (next, action) = step(paused, event);
            let (change, network) = match action {
                Action::Nothing => return remember(&files, &next),
                Action::Down => {
                    // Saved first, so a save that fails leaves the tunnel up.
                    remember(&files, &next)?;
                    if exit_only {
                        use_exit_node(false)?;
                    } else {
                        self.disconnect()?;
                    }
                    (if exit_only { "exit-off" } else { "paused" }, &current)
                }
                Action::Up => {
                    resume(trusted.home)?;
                    // Cleared last, so a resume that fails is tried again.
                    remember(&files, &next)?;
                    (if exit_only { "exit-on" } else { "resumed" }, paused)
                }
            };
            // Something else turned it on in the meantime; Activity has the pause already.
            if action == Action::Down && !paused.is_empty() {
                return Ok(());
            }
            tracing::info!(change, "trusted.changed");
            // Without a name it was the setting, not another network.
            record(change, if trusted.enabled { network } else { "" });
            return Ok(());
        }
        Err("the trusted networks kept changing during the check".into())
    }
}

/// Which network this computer is on, to see whether it changed during a router check.
fn network_of<S: System>() -> Option<(u32, String, Option<String>)> {
    S::attached().map(|one| (one.interface, one.ssid, one.router))
}

fn press(files: &TrustedFiles) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let pressed = now.to_string();
    // A full disk must not stop the switch.
    if let Err(error) = fs::write(files.path(backup::SWITCHED), &pressed) {
        tracing::warn!(%error, "trusted.switch.save_failed");
    }
    pressed
}

fn pressed(files: &TrustedFiles) -> String {
    fs::read_to_string(files.path(backup::SWITCHED)).unwrap_or_default()
}

/// Activity comes last and never undoes what was done.
fn record(change: &str, network: &str) {
    if let Err(error) = note(change, network) {
        tracing::warn!(%error, "trusted.activity.save_failed");
    }
}

/// Turns on again what a pause turned off.
fn resume(home: Home) -> Result<(), String> {
    match home {
        Home::Pause => preference("WantRunning", true.into()).map(drop),
        Home::Exit => use_exit_node(true),
    }
}

/// Tailscale remembers the exit node it turns off and turns that one on again. There is none to
/// turn on when the member chose None in the meantime.
fn use_exit_node(on: bool) -> Result<(), String> {
    if on && text(&local_api("GET", "prefs", None)?["InternalExitNodePrior"]).is_empty() {
        return Ok(());
    }
    let endpoint = format!("set-use-exit-node-enabled?enabled={on}");
    local_api("POST", &endpoint, None).map(drop)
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
        let until = Instant::now() + LONGEST_SETTLE;
        while Instant::now() < until && changes.recv_timeout(SETTLED).is_ok() {}
        let checked = device.check();
        if let Err(error) = &checked {
            tracing::warn!(%error, "trusted.check_failed");
        }
        failed = checked.is_err();
    }
}

/// Whether the tunnel runs and, where only that turns off at home, uses an exit node.
fn tunnel_running(exit_only: bool) -> Result<bool, String> {
    let status = local_api("GET", "status", None)?;
    let running = matches!(backend_state(&status), "Running" | "Starting");
    if !running || !exit_only {
        return Ok(running);
    }
    let preferences = local_api("GET", "prefs", None)?;
    Ok(!text(&preferences["ExitNodeID"]).is_empty())
}

/// The trusted network this computer is on, `-` for another one, empty without one.
fn current<S: System>(trusted: &Trusted, paused: &str) -> String {
    let mut attached = S::attached();
    // At home IPv4 may still be on its way, and the router check would fail.
    if !paused.is_empty() && attached.as_ref().is_some_and(|one| one.ipv6_only) {
        thread::sleep(IPV4_WAIT);
        attached = S::attached();
    }
    let Some(Attached {
        ssid, interface, ..
    }) = attached
    else {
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
                let answer = pin(&network.check, interface);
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

fn remember(files: &TrustedFiles, paused: &str) -> Result<(), String> {
    let path = files.path(backup::PAUSED);
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, format!("paused={paused}\n"))
        .and_then(|()| fs::rename(&temporary, &path))
        .map_err(|error| format!("{}: {error}", path.display()))
}
