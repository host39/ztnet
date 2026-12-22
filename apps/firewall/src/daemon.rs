//! `ztnet-firewalld daemon`: loads the rules into `table inet ztnet`, answers the two queues,
//! records Activity from the log group and serves the local API.

use std::collections::HashMap;
use std::ffi::CString;
use std::fs;
use std::io;
use std::net::IpAddr;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
use nix::unistd::{Gid, Group, Uid, User, getgrouplist};

use crate::activity::Activity;
use crate::apps::{self, Cgroup, Processes};
use crate::control::{self, Changed, Request, Response, Status};
use crate::netlink::{FAIL_OPEN, Log, OWNER, Queue, Queued};
use crate::packet::{self, Answer};
use crate::rules::{Connection, Policy, Reason, Rules, Scope};
use crate::ruleset::{
    self, CLASSIFY_QUEUE, DNS_QUEUE, Inputs, LOG_GROUP, MIN_TTL, Resolved, Routes,
};
use crate::system;

/// How many resolved addresses the helper remembers.
const MAX_RESOLVED: usize = 8192;

pub struct Options {
    pub rules: PathBuf,
    pub state: PathBuf,
    pub socket: PathBuf,
    pub group: String,
    pub confirm: Duration,
    pub cgroup_root: PathBuf,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            rules: PathBuf::from("/etc/ztnet/firewall.json"),
            state: PathBuf::from("/var/lib/ztnet"),
            socket: PathBuf::from("/run/ztnet/firewall.sock"),
            group: "ztnet".into(),
            confirm: Duration::from_secs(60),
            cgroup_root: PathBuf::from("/sys/fs/cgroup"),
        }
    }
}

struct Pending {
    previous: Rules,
    previous_on: bool,
    deadline: Instant,
}

struct State {
    options: Options,
    rules: Rules,
    /// Off keeps the rules but enforces none.
    on: bool,
    policy: Policy,
    pending: Option<Pending>,
    cgroups: HashMap<String, Cgroup>,
    resolved: HashMap<IpAddr, (String, Instant)>,
    routes: Routes,
    activity: Activity,
    uid_min: u32,
}

type Shared = Arc<Mutex<State>>;

fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Reads the rule document; a missing file is an empty one.
pub fn read_rules(path: &Path) -> Result<Rules, String> {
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
        .and_then(|()| fs::set_permissions(&temporary, fs::Permissions::from_mode(0o644)))
        .and_then(|()| fs::rename(&temporary, path))
        .map_err(|error| format!("cannot save {}: {error}", path.display()))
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

impl State {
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
            .filter(|(_, (_, expires))| *expires > now)
            .map(|(address, (domain, expires))| Resolved {
                address: *address,
                domain: domain.clone(),
                seconds: expires.duration_since(now).as_secs(),
            })
            .collect()
    }

    /// Replaces the table with the current policy and what the helper learned. If a cgroup
    /// vanished in between, the table is loaded again without the learned entries; they come
    /// back through the queues.
    fn load(&mut self) -> Result<(), String> {
        let root = self.options.cgroup_root.clone();
        self.cgroups.retain(|path, _| apps::exists(&root, path));
        let cgroups: Vec<Cgroup> = self.cgroups.values().cloned().collect();
        let resolved = self.resolved(Instant::now());
        let full = Inputs {
            policy: &self.policy,
            routes: &self.routes,
            cgroups: &cgroups,
            resolved: &resolved,
            uid_min: self.uid_min,
        };
        if system::nft(&ruleset::generate(&full)).is_ok() {
            return Ok(());
        }
        self.cgroups.clear();
        let bare = Inputs {
            policy: &self.policy,
            routes: &self.routes,
            cgroups: &[],
            resolved: &[],
            uid_min: self.uid_min,
        };
        system::nft(&ruleset::generate(&bare))
            .map_err(|error| format!("nftables refused the rules: {error}"))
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

    fn expire(&mut self) {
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

    fn handle(&mut self, request: Request, local: bool) -> Response {
        let changed = |state: &mut Self, rules, on| match state.change(rules, on, local) {
            Ok(changed) => Response::success(changed),
            Err(error) => Response::failure(error),
        };
        match request {
            Request::Status => Response::success(Status {
                on: self.on,
                enforcing: system::table_loaded(),
                apps: self.rules.apps.len(),
                cgroups: self.cgroups.len(),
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
                    .find(|existing| existing.app == rule.app)
                {
                    Some(existing) => *existing = rule,
                    None => rules.apps.push(rule),
                }
                changed(self, rules, self.on)
            }
            Request::Remove { app } => {
                let mut rules = self.rules.clone();
                let before = rules.apps.len();
                rules.apps.retain(|rule| rule.app != app);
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

    /// The verdict for a queued packet from a cgroup the table did not know; the cgroup is
    /// added to the table so its next packets do not wait.
    fn classify(&mut self, cgroup: Cgroup, flow: &packet::Flow) -> bool {
        if let Some(commands) = ruleset::add_cgroup(&self.policy, &cgroup)
            && let Err(error) = system::nft(&commands)
        {
            tracing::debug!(%error, path = %cgroup.path, "firewall.cgroup.add_failed");
        }
        let app = self
            .policy
            .lookup(cgroup.app_id.as_deref(), cgroup.executable.as_deref())
            .map(|(_, app)| app.app.clone());
        self.cgroups.insert(cgroup.path.clone(), cgroup);
        let domain = self.domain(flow.destination);
        let connection = Connection {
            app,
            destination: flow.destination,
            domain,
            path: Scope::Internet,
            network: None,
        };
        let verdict = self.policy.verdict(&connection);
        if let (false, Some(app), Some(reason)) = (verdict.allow, &connection.app, verdict.reason) {
            self.activity.record(
                app,
                flow.destination,
                connection.domain.clone(),
                reason,
                unix_now(),
            );
        }
        verdict.allow
    }

    fn domain(&self, address: IpAddr) -> Option<String> {
        self.resolved
            .get(&address)
            .filter(|(_, expires)| *expires > Instant::now())
            .map(|(domain, _)| domain.clone())
    }

    /// Remembers a DNS answer and opens its addresses for the apps that list the name.
    fn learn(&mut self, answer: Answer) {
        let now = Instant::now();
        if self.resolved.len() + answer.addresses.len() > MAX_RESOLVED {
            self.resolved.retain(|_, (_, expires)| *expires > now);
            if self.resolved.len() + answer.addresses.len() > MAX_RESOLVED {
                self.resolved.clear();
            }
        }
        let mut entries = Vec::new();
        for (address, ttl) in answer.addresses {
            let seconds = u64::from(ttl).max(MIN_TTL);
            self.resolved.insert(
                address,
                (answer.name.clone(), now + Duration::from_secs(seconds)),
            );
            entries.push(Resolved {
                address,
                domain: answer.name.clone(),
                seconds,
            });
        }
        let commands = ruleset::add_resolved(&self.policy, &entries);
        if !commands.is_empty()
            && let Err(error) = system::nft(&commands)
        {
            tracing::warn!(%error, name = %answer.name, "firewall.dns.add_failed");
        }
    }

    /// An entry from the log group: `ztnet <app index> <reason>`.
    fn logged(&mut self, prefix: &str, payload: &[u8]) {
        let mut words = prefix.split_whitespace();
        if words.next() != Some("ztnet") {
            return;
        }
        let index: Option<usize> = words.next().and_then(|index| index.parse().ok());
        let reason = match words.next() {
            Some("app") => Reason::App,
            Some("sites") => Reason::Sites,
            _ => return,
        };
        let (Some(app), Some((flow, _))) = (
            index.and_then(|index| self.policy.apps.get(index)),
            packet::parse(payload),
        ) else {
            return;
        };
        let app = app.app.clone();
        let domain = self.domain(flow.destination);
        self.activity
            .record(&app, flow.destination, domain, reason, unix_now());
    }
}

pub fn run(options: Options) -> Result<(), String> {
    system::requirements(&options.cgroup_root)?;
    let rules = read_rules(&options.rules)?;
    let on = !off_file(&options).exists();
    let policy =
        enforced(&rules, on).map_err(|error| format!("{}: {error}", options.rules.display()))?;
    let group = Group::from_name(&options.group)
        .ok()
        .flatten()
        .map(|group| group.gid);
    if group.is_none() {
        tracing::warn!(group = %options.group, "firewall.group.missing");
    }
    fs::create_dir_all(&options.state)
        .map_err(|error| format!("{}: {error}", options.state.display()))?;

    // The queues and the log group are bound before the table exists, so no packet waits in a
    // queue nobody reads.
    let classify = Queue::open(CLASSIFY_QUEUE, 256, OWNER)
        .map_err(|error| format!("cannot bind queue {CLASSIFY_QUEUE}: {error}"))?;
    let dns = Queue::open(DNS_QUEUE, 0xffff, FAIL_OPEN)
        .map_err(|error| format!("cannot bind queue {DNS_QUEUE}: {error}"))?;
    let log = Log::open(LOG_GROUP, 128)
        .map_err(|error| format!("cannot bind log group {LOG_GROUP}: {error}"))?;

    let activity = Activity::load(&options.state.join("activity.json"), unix_now());
    let socket = options.socket.clone();
    let mut state = State {
        options,
        rules,
        on,
        policy,
        pending: None,
        cgroups: HashMap::new(),
        resolved: HashMap::new(),
        routes: system::routes(),
        activity,
        uid_min: system::uid_min(),
    };
    state.load()?;
    tracing::info!(apps = state.policy.apps.len(), "firewall.rules.loaded");
    let shared: Shared = Arc::new(Mutex::new(state));

    let _ = fs::remove_file(&socket);
    let listener =
        UnixListener::bind(&socket).map_err(|error| format!("{}: {error}", socket.display()))?;
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o660))
        .map_err(|error| error.to_string())?;

    spawn("classify", {
        let shared = shared.clone();
        move || classify_loop(classify, &shared)
    });
    spawn("dns", {
        let shared = shared.clone();
        move || dns_loop(dns, &shared)
    });
    spawn("log", {
        let shared = shared.clone();
        move || log_loop(log, &shared)
    });
    spawn("timer", {
        let shared = shared.clone();
        move || timer_loop(&shared)
    });
    let _ = sd_notify::notify(&[sd_notify::NotifyState::Ready]);

    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let shared = shared.clone();
        thread::spawn(move || serve(&stream, &shared, group));
    }
    Ok(())
}

fn spawn(name: &str, work: impl FnOnce() -> io::Result<()> + Send + 'static) {
    let name = name.to_string();
    let _ = thread::Builder::new().name(name.clone()).spawn(move || {
        if let Err(error) = work() {
            // A dead reader would leave packets waiting forever; systemd restarts the helper.
            tracing::error!(%error, thread = %name, "firewall.thread.failed");
            std::process::exit(1);
        }
        Ok::<(), io::Error>(())
    });
}

fn classify_loop(mut queue: Queue, shared: &Shared) -> io::Result<()> {
    let processes = Processes::new();
    loop {
        for Queued { id, uid, payload } in queue.receive()? {
            let accept = packet::parse(&payload).is_some_and(|(flow, _)| {
                // The /proc search runs outside the lock.
                processes
                    .owner(&flow, uid)
                    .is_some_and(|cgroup| lock(shared).classify(cgroup, &flow))
            });
            queue.verdict(id, accept)?;
        }
    }
}

fn dns_loop(mut queue: Queue, shared: &Shared) -> io::Result<()> {
    loop {
        for Queued { id, payload, .. } in queue.receive()? {
            if let Some(answer) =
                packet::parse(&payload).and_then(|(flow, data)| packet::dns(&flow, data))
            {
                lock(shared).learn(answer);
            }
            queue.verdict(id, true)?;
        }
    }
}

fn log_loop(mut log: Log, shared: &Shared) -> io::Result<()> {
    loop {
        for entry in log.receive()? {
            lock(shared).logged(&entry.prefix, &entry.payload);
        }
    }
}

/// Rolls back unconfirmed remote changes, follows route changes, saves Activity and forgets
/// cgroups that are gone.
fn timer_loop(shared: &Shared) -> io::Result<()> {
    let mut tick: u64 = 0;
    loop {
        thread::sleep(Duration::from_secs(1));
        tick += 1;
        let mut state = lock(shared);
        state.expire();
        if tick.is_multiple_of(15) {
            let routes = system::routes();
            if routes != state.routes {
                state.routes = routes;
                if let Err(error) = state.load() {
                    tracing::error!(%error, "firewall.routes.reload_failed");
                }
            }
            let root = state.options.cgroup_root.clone();
            state.cgroups.retain(|path, _| apps::exists(&root, path));
            let now = Instant::now();
            state.resolved.retain(|_, (_, expires)| *expires > now);
        }
        if tick.is_multiple_of(60) && state.activity.changed {
            let path = state.options.state.join("activity.json");
            if let Err(error) = state.activity.save(&path) {
                tracing::warn!(%error, "firewall.activity.save_failed");
            }
        }
    }
}

/// Whether a user may change rules: root, or a member of the `ztnet` group.
fn authorized(uid: u32, group: Option<Gid>) -> bool {
    if uid == 0 {
        return true;
    }
    let Some(group) = group else { return false };
    let Ok(Some(user)) = User::from_uid(Uid::from_raw(uid)) else {
        return false;
    };
    let Ok(name) = CString::new(user.name) else {
        return false;
    };
    getgrouplist(&name, user.gid).is_ok_and(|groups| groups.contains(&group))
}

fn serve(stream: &UnixStream, shared: &Shared, group: Option<Gid>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let Ok(credentials) = getsockopt(stream, PeerCredentials) else {
        return;
    };
    let (uid, pid) = (
        credentials.uid(),
        u32::try_from(credentials.pid()).unwrap_or(0),
    );
    let response = if !authorized(uid, group) {
        tracing::warn!(uid, "firewall.control.denied");
        Response::failure("only root and members of the ztnet group may use the firewall helper")
    } else {
        match control::read_request(stream) {
            Ok(request) => {
                let local = system::local_caller(pid, uid);
                lock(shared).handle(request, local)
            }
            Err(error) => Response::failure(format!("unreadable request: {error}")),
        }
    };
    let _ = control::write_response(stream, &response);
}
