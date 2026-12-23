//! The connect switch and the trusted networks (ADR-008), as the `ztnet` command decides them on
//! Linux.

use std::fs;

use serde_json::Value;
use ztnet_windows::{Connection, Route, signed_in, wifi_name};

use crate::backup::{self, Home, Trusted, TrustedFiles, TrustedNetwork};
use crate::control::Request;
use crate::desktop::{backend_state, note, preference, stay_connected};
use crate::device::{Device, Here};
use crate::tailscaled::local_api;
use crate::trusted::{Action, Event, Memory, step};
use crate::windows::router::pin;
use crate::windows::service::{Shared, answer};

const TAILSCALE: &str = "Tailscale";
const STATE: &str = "trusted-state";

/// This computer, for one request of a member or for the service itself.
pub struct Member<'a> {
    pub shared: &'a Shared,
    pub connection: Option<&'a Connection>,
    /// Whether the member sits at the computer.
    pub local: bool,
}

impl Device for Member<'_> {
    fn firewall(&self, request: Request) -> Result<Value, String> {
        let response = answer(self.shared, request, self.local);
        if response.ok {
            Ok(response.result.unwrap_or_default())
        } else {
            Err(response.error.unwrap_or_default())
        }
    }

    /// On Windows a network belongs to the person who joined it.
    fn as_member<T>(&self, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        match self.connection {
            Some(connection) => connection
                .as_client(work)
                .map_err(|error| format!("cannot act for you: {error}"))?,
            None => work(),
        }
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
            step(&memory, Event::On, &current(&trusted)).0
        } else {
            step(&memory, Event::Off, "").0
        };
        note(name, if on { &next.anyway } else { &memory.paused })?;
        remember(&files, &next)
    }

    fn here(&self) -> Result<Option<Here>, String> {
        let Some(route) = default_route() else {
            return Ok(None);
        };
        let check = router(&route);
        let trusted = match current(&TrustedFiles::new().read()?) {
            name if name == "-" => String::new(),
            name => name,
        };
        Ok(Some(Here {
            ssid: wifi_name(route.interface_id).unwrap_or_default(),
            pin: check.as_deref().map(pin).unwrap_or_default(),
            check: check.unwrap_or_default(),
            trusted,
        }))
    }

    fn trust(&self, name: &str, any: bool, check: Option<&str>) -> Result<(), String> {
        if name.is_empty() || name == "-" || name.chars().any(char::is_control) {
            return Err(format!("the name {name:?} is not allowed"));
        }
        let route = default_route().ok_or("this computer has no network to trust")?;
        let check = match check {
            Some(check) if backup::valid_check(check) => check.to_string(),
            Some(_) => return Err("the check must be host:port".into()),
            None => router(&route).ok_or("this network has no router to check")?,
        };
        let ssid = if any {
            String::new()
        } else {
            wifi_name(route.interface_id).unwrap_or_default()
        };
        if ssid.chars().any(char::is_control) {
            return Err("the Wi-Fi name has characters that are not allowed".into());
        }
        let pin = pin(&check);
        if pin.is_empty() {
            return Err(format!(
                "the router check {check} does not answer with TLS on this network"
            ));
        }
        self.change(|trusted| {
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
        self.change(|trusted| {
            let before = trusted.networks.len();
            trusted.networks.retain(|network| network.name != name);
            if trusted.networks.len() == before {
                return Err(format!("{name} is not a trusted network"));
            }
            Ok(())
        })
    }

    fn pause_on_trusted(&self, on: bool) -> Result<(), String> {
        self.change(|trusted| {
            trusted.enabled = on;
            Ok(())
        })
    }

    fn at_home(&self, home: Home) -> Result<(), String> {
        self.change(|trusted| {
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
        let current = current(&trusted);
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

impl Member<'_> {
    /// Tailscale lets only the person who joined the network disconnect it. The service itself
    /// asks as whoever is signed in.
    fn disconnect(&self) -> Result<(), String> {
        let off = || preference("WantRunning", false.into()).map(|_| ());
        if self.connection.is_some() {
            return self.as_member(off);
        }
        let mut refused = "nobody is signed in to Windows".to_string();
        for user in signed_in().map_err(|error| error.to_string())? {
            match user.act(off).map_err(|error| error.to_string()).flatten() {
                Ok(()) => return Ok(()),
                Err(error) => refused = error,
            }
        }
        Err(refused)
    }

    fn change(
        &self,
        change: impl FnOnce(&mut Trusted) -> Result<(), String>,
    ) -> Result<(), String> {
        {
            let _lock = backup::lock()?;
            let files = TrustedFiles::new();
            let mut trusted = files.read()?;
            change(&mut trusted)?;
            files.write(&trusted)?;
        }
        self.check()
    }
}

/// Whether the tunnel runs and, where only that turns off at home, uses an exit node.
fn tunnel_running(exit_only: bool) -> bool {
    local_api("GET", "status", None).is_ok_and(|status| {
        matches!(backend_state(&status), "Running" | "Starting")
            && (!exit_only || !status["ExitNodeStatus"].is_null())
    })
}

/// The way to the internet outside the tunnel.
fn default_route() -> Option<Route> {
    let routes = ztnet_windows::routes()
        .inspect_err(|error| tracing::warn!(%error, "trusted.routes.unknown"))
        .ok()?;
    routes
        .into_iter()
        .filter(|route| {
            route.prefix == 0 && route.destination.is_ipv4() && route.interface != TAILSCALE
        })
        .min_by_key(|route| route.metric)
}

fn router(route: &Route) -> Option<String> {
    route.gateway.map(|gateway| format!("{gateway}:443"))
}

/// The trusted network this computer is on, `-` for another one, empty without one.
fn current(trusted: &Trusted) -> String {
    let Some(route) = default_route() else {
        return String::new();
    };
    let ssid = wifi_name(route.interface_id).unwrap_or_default();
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
