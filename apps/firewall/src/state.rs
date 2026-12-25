//! The firewall's state, the same on every system: the rules and whether they are on, a remote
//! change waiting for confirmation, what DNS answers showed, and Activity. An `Enforcer` makes the
//! system hold the rules.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::activity::Activity;
use crate::control::{Changed, Request, Response, Status};
use crate::rules::{Network, Policy, Reason, Rules, same_app};

/// How many resolved addresses the helper remembers.
const MAX_RESOLVED: usize = 8192;
/// Domain entries live at least this long, whatever the record's TTL.
pub const MIN_TTL: u64 = 60;
const ACTIVITY: &str = "activity.json";
/// The tailnet's own addresses.
pub const TAILNET: [&str; 2] = ["100.64.0.0/10", "fd7a:115c:a1e0::/48"];

/// The addresses that are always open: the tailnet with its accepted routes, and the local LAN.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Routes {
    pub tailnet: Vec<Network>,
    pub lan: Vec<Network>,
}

/// The shortest prefix that still is a local network, for IPv4 and IPv6. A wider one, such as
/// the `/1` a hostile network hands out, is a way to the internet.
const WIDEST_LAN: (u8, u8) = (8, 48);

pub fn local_size(network: &Network) -> bool {
    let widest = if network.is_ipv4() {
        WIDEST_LAN.0
    } else {
        WIDEST_LAN.1
    };
    network.prefix >= widest
}

/// An address a listed domain resolved to, with the seconds it stays valid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub address: IpAddr,
    pub domain: String,
    pub seconds: u64,
}

/// The addresses a DNS answer gave for the name that was asked, with their TTLs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub name: String,
    pub addresses: Vec<(IpAddr, u32)>,
}

/// What makes the system hold the rules.
pub trait Enforcer {
    /// Replaces everything enforced. After an error the previous rules still hold.
    fn load(&mut self, policy: &Policy, resolved: &[Resolved]) -> Result<(), String>;
    /// Opens newly resolved addresses for the apps that list their names.
    fn open(&mut self, policy: &Policy, resolved: &[Resolved]) -> Result<(), String>;
    /// Whether the system holds the rules of this policy right now.
    fn enforcing(&self, policy: &Policy) -> bool;
    /// How many programs it has told apart.
    fn known(&self) -> usize;
}

pub struct Options {
    pub rules: PathBuf,
    pub state: PathBuf,
    /// How long a change from a remote session waits for its confirmation.
    pub confirm: Duration,
}

struct Pending {
    previous: Rules,
    previous_on: bool,
    deadline: Instant,
}

pub struct State<E> {
    options: Options,
    rules: Rules,
    /// Off keeps the rules but enforces none.
    on: bool,
    pub policy: Policy,
    pending: Option<Pending>,
    resolved: HashMap<(IpAddr, String), Instant>,
    pub enforcer: E,
    activity: Activity,
}

pub type Shared<E> = Arc<Mutex<State<E>>>;

pub fn lock<E>(shared: &Shared<E>) -> MutexGuard<'_, State<E>> {
    shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Reads the rule document; a missing file is an empty one.
fn read_rules(path: &Path) -> Result<Rules, String> {
    match fs::read(path) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", path.display()))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Rules::default()),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

/// Writes the rule document with a rename, readable by everyone and written only by root.
fn write_rules(path: &Path, rules: &Rules) -> Result<(), String> {
    let temporary = path.with_extension("tmp");
    let mut bytes = serde_json::to_vec_pretty(rules).map_err(|error| error.to_string())?;
    bytes.push(b'\n');
    fs::write(&temporary, bytes)
        .and_then(|()| readable(&temporary))
        .and_then(|()| fs::rename(&temporary, path))
        .map_err(|error| format!("cannot save {}: {error}", path.display()))
}

#[cfg(unix)]
fn readable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o644))
}

/// Only the service reads the file on Windows; the directory's permissions keep others out.
#[cfg(windows)]
fn readable(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// A setting that is off while its file exists, so a new device enforces its rules.
fn off_file(options: &Options) -> PathBuf {
    options.state.join("firewall-off")
}

fn enforced(rules: &Rules, on: bool) -> Result<Policy, String> {
    let policy = rules.validate().map_err(|error| error.to_string())?;
    if on {
        return Ok(policy);
    }
    Rules::default()
        .validate()
        .map_err(|error| error.to_string())
}

impl<E: Enforcer> State<E> {
    /// Reads the saved rules and enforces them.
    pub fn open(options: Options, enforcer: E) -> Result<Self, String> {
        let rules = read_rules(&options.rules)?;
        let on = !off_file(&options).exists();
        let policy = enforced(&rules, on)
            .map_err(|error| format!("{}: {error}", options.rules.display()))?;
        let activity = Activity::load(&options.state.join(ACTIVITY), unix_now());
        let mut state = Self {
            options,
            rules,
            on,
            policy,
            pending: None,
            resolved: HashMap::new(),
            enforcer,
            activity,
        };
        state.load()?;
        tracing::info!(apps = state.policy.apps.len(), "firewall.rules.loaded");
        Ok(state)
    }

    /// Puts the rules back when something else removed them, such as `nft flush ruleset`.
    pub fn restore(&mut self) {
        if !self.enforcer.enforcing(&self.policy) {
            tracing::warn!("firewall.rules.gone");
            if let Err(error) = self.load() {
                tracing::error!(%error, "firewall.rules.restore_failed");
            }
        }
    }

    fn save(&self) -> Result<(), String> {
        write_rules(&self.options.rules, &self.rules)?;
        let path = off_file(&self.options);
        let result = if self.on {
            match fs::remove_file(&path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                other => other,
            }
        } else {
            fs::write(&path, "")
        };
        result.map_err(|error| format!("cannot save {}: {error}", path.display()))
    }

    fn resolved(&self, now: Instant) -> Vec<Resolved> {
        self.resolved
            .iter()
            .filter(|(_, expires)| **expires > now)
            .map(|((address, domain), expires)| Resolved {
                address: *address,
                domain: domain.clone(),
                seconds: expires.duration_since(now).as_secs(),
            })
            .collect()
    }

    /// Enforces the current policy with what the helper learned.
    pub fn load(&mut self) -> Result<(), String> {
        let resolved = self.resolved(Instant::now());
        self.enforcer.load(&self.policy, &resolved)
    }

    fn apply(&mut self, rules: Rules, on: bool) -> Result<(), String> {
        let policy = enforced(&rules, on)?;
        let previous = std::mem::replace(&mut self.policy, policy);
        if let Err(error) = self.load() {
            self.policy = previous;
            return Err(error);
        }
        self.rules = rules;
        self.on = on;
        Ok(())
    }

    /// Applies a change. One made at the device is saved at once; one from a remote session is
    /// undone after the confirmation window unless confirmed.
    fn change(&mut self, rules: Rules, on: bool, local: bool) -> Result<Changed, String> {
        let previous = (self.rules.clone(), self.on);
        self.apply(rules, on)?;
        if local {
            self.pending = None;
            self.save()?;
            return Ok(Changed { pending: None });
        }
        let (previous, previous_on) = self
            .pending
            .take()
            .map_or(previous, |pending| (pending.previous, pending.previous_on));
        self.pending = Some(Pending {
            previous,
            previous_on,
            deadline: Instant::now() + self.options.confirm,
        });
        tracing::info!(
            seconds = self.options.confirm.as_secs(),
            "firewall.change.pending"
        );
        Ok(Changed {
            pending: Some(self.options.confirm.as_secs()),
        })
    }

    fn confirm(&mut self) -> Result<(), String> {
        if self.pending.take().is_none() {
            return Err("there is no change waiting for confirmation".into());
        }
        self.save()
    }

    pub fn expire(&mut self) {
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.deadline <= Instant::now())
        {
            let Some(pending) = self.pending.take() else {
                return;
            };
            match self.apply(pending.previous, pending.previous_on) {
                Ok(()) => tracing::warn!("firewall.change.rolled_back"),
                Err(error) => tracing::error!(%error, "firewall.change.rollback_failed"),
            }
        }
    }

    pub fn handle(&mut self, request: Request, local: bool) -> Response {
        let changed = |state: &mut Self, rules, on| match state.change(rules, on, local) {
            Ok(changed) => Response::success(changed),
            Err(error) => Response::failure(error),
        };
        match request {
            Request::Status => Response::success(Status {
                on: self.on,
                enforcing: self.enforcer.enforcing(&self.policy),
                apps: self.rules.apps.len(),
                cgroups: self.enforcer.known(),
                pending: self.pending.as_ref().map(|pending| {
                    pending
                        .deadline
                        .saturating_duration_since(Instant::now())
                        .as_secs()
                }),
            }),
            Request::Rules => Response::success(&self.rules),
            Request::Replace { rules } => changed(self, rules, self.on),
            Request::Switch { on } => changed(self, self.rules.clone(), on),
            Request::Put { rule } => {
                let mut rules = self.rules.clone();
                match rules
                    .apps
                    .iter_mut()
                    .find(|existing| same_app(&existing.app, &rule.app))
                {
                    Some(existing) => *existing = rule,
                    None => rules.apps.push(rule),
                }
                changed(self, rules, self.on)
            }
            Request::Remove { app } => {
                let mut rules = self.rules.clone();
                let before = rules.apps.len();
                rules.apps.retain(|rule| !same_app(&rule.app, &app));
                if rules.apps.len() == before {
                    return Response::failure(format!("{app} has no rule"));
                }
                changed(self, rules, self.on)
            }
            Request::Confirm => match self.confirm() {
                Ok(()) => Response::success(Changed { pending: None }),
                Err(error) => Response::failure(error),
            },
            Request::Activity => Response::success(self.activity.list(unix_now())),
        }
    }

    /// Remembers a DNS answer and opens its addresses for the apps that list the name.
    pub fn learn(&mut self, answer: Answer) {
        let now = Instant::now();
        if self.resolved.len() + answer.addresses.len() > MAX_RESOLVED {
            self.resolved.retain(|_, expires| *expires > now);
            if self.resolved.len() + answer.addresses.len() > MAX_RESOLVED {
                self.resolved.clear();
            }
        }
        let mut entries = Vec::new();
        for (address, ttl) in answer.addresses {
            let seconds = u64::from(ttl).max(MIN_TTL);
            self.resolved.insert(
                (address, answer.name.clone()),
                now + Duration::from_secs(seconds),
            );
            entries.push(Resolved {
                address,
                domain: answer.name.clone(),
                seconds,
            });
        }
        if let Err(error) = self.enforcer.open(&self.policy, &entries) {
            tracing::warn!(%error, name = %answer.name, "firewall.dns.add_failed");
        }
    }

    /// The name an address was last known by.
    pub fn domain(&self, address: IpAddr) -> Option<String> {
        self.resolved
            .iter()
            .filter(|((known, _), expires)| *known == address && **expires > Instant::now())
            .max_by_key(|(_, expires)| **expires)
            .map(|((_, domain), _)| domain.clone())
    }

    /// Notes a blocked attempt of the app at `index` in the policy.
    pub fn blocked(&mut self, index: usize, destination: IpAddr, reason: Reason) {
        let Some(app) = self.policy.apps.get(index).map(|app| app.app.clone()) else {
            return;
        };
        let domain = self.domain(destination);
        self.activity
            .record(&app, destination, domain, reason, unix_now());
    }

    pub fn save_activity(&mut self) {
        if self.activity.changed
            && let Err(error) = self.activity.save(&self.options.state.join(ACTIVITY))
        {
            tracing::warn!(%error, "firewall.activity.save_failed");
        }
    }

    pub fn forget_expired(&mut self) {
        let now = Instant::now();
        self.resolved.retain(|_, expires| *expires > now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Kernel {
        loaded: Option<usize>,
    }

    impl Enforcer for Kernel {
        fn load(&mut self, policy: &Policy, _: &[Resolved]) -> Result<(), String> {
            self.loaded = Some(policy.apps.len());
            Ok(())
        }
        fn open(&mut self, _: &Policy, _: &[Resolved]) -> Result<(), String> {
            Ok(())
        }
        fn enforcing(&self, policy: &Policy) -> bool {
            self.loaded == Some(policy.apps.len())
        }
        fn known(&self) -> usize {
            0
        }
    }

    fn options(directory: &Path) -> Options {
        Options {
            rules: directory.join("firewall.json"),
            state: directory.into(),
            confirm: Duration::from_secs(60),
        }
    }

    fn open(directory: &Path) -> State<Kernel> {
        State::open(options(directory), Kernel::default()).expect("starts")
    }

    fn status(state: &mut State<Kernel>) -> Status {
        let response = state.handle(Request::Status, true);
        serde_json::from_value(response.result.expect("data")).expect("a status")
    }

    fn block(state: &mut State<Kernel>, app: &str) {
        let rule = serde_json::from_value(serde_json::json!({"app": app, "mode": "block"}))
            .expect("a rule");
        assert_eq!(state.handle(Request::Put { rule }, true).error, None);
    }

    fn directory(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("ztnet-state-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("a directory");
        path
    }

    #[test]
    fn rules_that_are_gone_are_put_back() {
        let directory = directory("gone");
        let mut state = open(&directory);
        block(&mut state, "one");
        state.enforcer.loaded = None;
        assert!(!status(&mut state).enforcing);
        state.restore();
        assert!(status(&mut state).enforcing);
        fs::remove_dir_all(directory).expect("removed");
    }
}
