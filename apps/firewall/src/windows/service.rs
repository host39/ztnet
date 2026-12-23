//! What Windows runs: enforces the rules, learns the addresses of listed sites, pauses on trusted
//! networks, and answers the pipes of the command line and the desktop app.

use std::fs::{self, File};
use std::io;
use std::net::ToSocketAddrs;
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use ztnet_windows::{
    Connection, DnsAnswer, Drops, FIREWALL_PIPE, Listener, NETWORK_PIPE, Service,
    on_address_change, private_directory, watch_dns,
};

use crate::control::{self, Request, Response};
use crate::desktop;
use crate::device::Device;
use crate::rules::{AppRule, Mode};
use crate::state::{self, Answer, Options, State, lock};
use crate::windows::filters::Filters;
use crate::windows::member::Member;
use crate::windows::{programs, state_directory};

pub const SERVICE: Service = Service {
    name: "ZTNET",
    display_name: "ZTNET",
    description: "Enforces ZTNET's per-app firewall rules and pauses the private network on trusted networks. The rules stay in force while it is stopped.",
    // The Windows Filtering Platform.
    after: "BFE",
    main,
};

pub type Shared = state::Shared<Filters>;

/// How long an address of a listed site stays open. Windows does not tell the answer's own time.
const LEARNED: u32 = 60 * 60;
/// How often the listed sites are looked up.
const LOOK_UP: Duration = Duration::from_secs(300);
/// A change of networks comes as several events.
const SETTLED: Duration = Duration::from_secs(2);
/// When a check of the trusted network failed, such as before anyone signed in.
const RETRY: Duration = Duration::from_mins(1);
/// How long a client may take to send its request.
const REQUEST: Duration = Duration::from_secs(10);
const LOG: &str = "service.log";
const MAX_LOG: u64 = 1 << 20;

fn main(ready: &dyn Fn(), stopped: &Receiver<()>) -> Result<(), String> {
    let directory = state_directory();
    private_directory(&directory).map_err(|error| error.to_string())?;
    let log = open_log(&directory.join(LOG)).map_err(|error| error.to_string())?;
    tracing_subscriber::fmt()
        .with_writer(Mutex::new(log))
        .with_ansi(false)
        .with_max_level(tracing::Level::INFO)
        .init();
    let result = start(&directory, ready, stopped);
    if let Err(error) = &result {
        tracing::error!(%error, "service.failed");
    }
    result
}

fn open_log(path: &Path) -> io::Result<File> {
    if fs::metadata(path).is_ok_and(|log| log.len() > MAX_LOG) {
        fs::rename(path, path.with_extension("old.log"))?;
    }
    File::options().create(true).append(true).open(path)
}

fn start(directory: &Path, ready: &dyn Fn(), stopped: &Receiver<()>) -> Result<(), String> {
    let options = Options {
        rules: directory.join("firewall.json"),
        state: directory.into(),
        confirm: Duration::from_secs(60),
    };
    let filters = Filters::new().map_err(|error| format!("Windows Filtering Platform: {error}"))?;
    let shared: Shared = Arc::new(Mutex::new(State::open(options, filters)?));

    let (sender, dropped) = channel();
    let _drops = Drops::watch(sender)
        .inspect_err(|error| tracing::error!(%error, "firewall.activity.unavailable"));
    let (changed, changes) = channel();
    // One look at the network after the start.
    let _ = changed.send(());
    on_address_change(move || {
        let _ = changed.send(());
    })
    .map_err(|error| format!("cannot follow network changes: {error}"))?;
    let bind = |pipe| Listener::bind(pipe).map_err(|error| format!("{pipe}: {error}"));
    let (firewall, network) = (bind(FIREWALL_PIPE)?, bind(NETWORK_PIPE)?);

    let run = |name: &str, work: fn(&Shared)| {
        let shared = shared.clone();
        spawn(name, move || work(&shared));
    };
    run("timer", keep);
    run("dns", learn);
    run("sites", look_up);
    let blocked = shared.clone();
    spawn("activity", move || {
        for (filter, address) in dropped {
            let mut state = lock(&blocked);
            if let Some((index, reason)) = state.enforcer.blocked(filter) {
                state.blocked(index, address, reason);
            }
        }
        // Nothing sends when Windows reports no drops.
        thread::park();
    });
    let trusted = shared.clone();
    spawn("trusted", move || follow_networks(&trusted, &changes));
    let rules = shared.clone();
    spawn("firewall", move || {
        serve(firewall, &rules, firewall_request)
    });
    let member = shared.clone();
    spawn("network", move || serve(network, &member, network_request));

    ready();
    let _ = stopped.recv();
    lock(&shared).save_activity();
    Ok(())
}

/// Runs work that never ends. If it does, Windows starts the service again.
fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    let name = name.to_string();
    let _ = thread::Builder::new().name(name.clone()).spawn(move || {
        let ended = Ended(name);
        work();
        drop(ended);
    });
}

/// Also ends the service when the work panicked.
struct Ended(String);

impl Drop for Ended {
    fn drop(&mut self) {
        tracing::error!(thread = %self.0, "service.thread.ended");
        std::process::exit(1);
    }
}

/// Rolls back unconfirmed remote changes, saves Activity, and follows routes and programs.
fn keep(shared: &Shared) {
    let mut tick: u64 = 0;
    loop {
        thread::sleep(Duration::from_secs(1));
        tick += 1;
        let mut state = lock(shared);
        state.expire();
        if tick.is_multiple_of(15) {
            state.forget_expired();
            if let Err(error) = state.load() {
                tracing::error!(%error, "firewall.reload_failed");
            }
        }
        if tick.is_multiple_of(60) {
            state.save_activity();
        }
    }
}

/// Learns from every answer Windows gives to a program.
fn learn(shared: &Shared) {
    loop {
        let result = watch_dns(|DnsAnswer { name, addresses }| {
            let addresses = addresses.into_iter().map(|one| (one, LEARNED)).collect();
            lock(shared).learn(Answer { name, addresses });
        });
        // The sites that `look_up` finds keep working.
        tracing::error!(error = ?result.err(), "firewall.dns.unavailable");
        thread::sleep(Duration::from_secs(10));
    }
}

/// Looks up the listed sites, so they open before an app asks, and when it does not ask Windows.
fn look_up(shared: &Shared) {
    let mut known = Vec::new();
    let mut waited = Duration::ZERO;
    loop {
        let domains: Vec<String> = {
            let state = lock(shared);
            let listed = state.policy.apps.iter().flat_map(|app| &app.domains);
            listed.cloned().collect()
        };
        if domains != known || waited >= LOOK_UP {
            for domain in &domains {
                for name in [domain.clone(), format!("www.{domain}")] {
                    let Ok(found) = (name.as_str(), 443).to_socket_addrs() else {
                        continue;
                    };
                    let addresses = found.map(|address| (address.ip(), LEARNED)).collect();
                    lock(shared).learn(Answer { name, addresses });
                }
            }
            known = domains;
            waited = Duration::ZERO;
        }
        thread::sleep(Duration::from_secs(1));
        waited += Duration::from_secs(1);
    }
}

fn follow_networks(shared: &Shared, changes: &Receiver<()>) {
    let service = Member {
        shared,
        connection: None,
        local: true,
    };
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
        let checked = service.check();
        if let Err(error) = &checked {
            tracing::warn!(%error, "trusted.check_failed");
        }
        failed = checked.is_err();
    }
}

fn serve(
    mut listener: Listener,
    shared: &Shared,
    handle: fn(&Shared, &mut Connection) -> io::Result<Response>,
) {
    loop {
        match listener.accept(REQUEST) {
            Ok(mut connection) => {
                let shared = shared.clone();
                thread::spawn(move || {
                    let response = handle(&shared, &mut connection).unwrap_or_else(|error| {
                        Response::failure(format!("unreadable request: {error}"))
                    });
                    let _ = control::write_response(&mut connection.stream, &response);
                });
            }
            Err(error) => {
                tracing::error!(%error, "service.pipe.failed");
                return;
            }
        }
    }
}

fn firewall_request(shared: &Shared, connection: &mut Connection) -> io::Result<Response> {
    let request = control::read_request(&mut connection.stream)?;
    Ok(answer(shared, request, connection.at_the_computer()))
}

fn network_request(shared: &Shared, connection: &mut Connection) -> io::Result<Response> {
    let request = control::read_request(&mut connection.stream)?;
    let member = Member {
        shared,
        local: connection.at_the_computer(),
        connection: Some(connection),
    };
    Ok(match desktop::handle(request, &member) {
        Ok(value) => Response::success(value),
        Err(error) => Response::failure(error),
    })
}

/// Answers a request about the firewall.
pub fn answer(shared: &Shared, request: Request, local: bool) -> Response {
    let refused = match &request {
        Request::Put { rule } => possible(rule).and_then(|()| present(rule)),
        Request::Replace { rules } => rules.apps.iter().try_for_each(possible),
        _ => Ok(()),
    };
    match refused {
        Ok(()) => lock(shared).handle(request, local),
        Err(error) => Response::failure(error),
    }
}

/// Windows chooses the way of a connection before it can say which app opened it.
fn possible(rule: &AppRule) -> Result<(), String> {
    if rule.skip_exit {
        return Err("Skip Exit Node does not exist on Windows".into());
    }
    Ok(())
}

/// A new rule must hold for something, or it would only look like one.
fn present(rule: &AppRule) -> Result<(), String> {
    let found = programs::of(&rule.app)
        .iter()
        .any(|program| program.is_file());
    if rule.mode == Mode::Allow || found {
        return Ok(());
    }
    Err(format!("there is no program {} on this computer", rule.app))
}
