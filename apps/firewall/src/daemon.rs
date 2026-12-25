//! `ztnet-firewalld daemon`: loads the rules into `table inet ztnet`, answers the two queues,
//! records Activity from the log group and serves the local API.

use std::collections::HashMap;
use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
use nix::unistd::{Gid, Group, Uid, User, getgrouplist};

use crate::apps::{self, Cgroup, Processes};
use crate::control::{self, Response};
use crate::netlink::{FAIL_OPEN, Log, OWNER, Queue, Queued};
use crate::packet;
use crate::rules::{Policy, Reason};
use crate::ruleset::{self, CLASSIFY_QUEUE, DNS_QUEUE, Inputs, LOG_GROUP};
use crate::state::{self, Enforcer, Resolved, Routes, State, lock};
use crate::system;
use crate::verdict::{Connection, Scope};

pub struct Options {
    pub firewall: state::Options,
    pub socket: PathBuf,
    pub group: String,
    pub cgroup_root: PathBuf,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            firewall: state::Options {
                rules: PathBuf::from("/etc/ztnet/firewall.json"),
                state: PathBuf::from("/var/lib/ztnet"),
                confirm: Duration::from_secs(60),
            },
            socket: PathBuf::from("/run/ztnet/firewall.sock"),
            group: "ztnet".into(),
            cgroup_root: PathBuf::from("/sys/fs/cgroup"),
        }
    }
}

/// `table inet ztnet`, and the cgroups in it.
struct Nftables {
    cgroup_root: PathBuf,
    cgroups: HashMap<String, Cgroup>,
    routes: Routes,
    uid_min: u32,
}

type Shared = state::Shared<Nftables>;

impl Nftables {
    fn forget_gone(&mut self) {
        let root = &self.cgroup_root;
        self.cgroups.retain(|path, _| apps::exists(root, path));
    }
}

impl Enforcer for Nftables {
    /// If a cgroup vanished in between, the table is loaded again without the learned entries;
    /// they come back through the queues.
    fn load(&mut self, policy: &Policy, resolved: &[Resolved]) -> Result<(), String> {
        self.forget_gone();
        let cgroups: Vec<Cgroup> = self.cgroups.values().cloned().collect();
        let full = Inputs {
            policy,
            routes: &self.routes,
            cgroups: &cgroups,
            resolved,
            uid_min: self.uid_min,
        };
        if system::nft(&ruleset::generate(&full)).is_ok() {
            return Ok(());
        }
        self.cgroups.clear();
        let bare = Inputs {
            cgroups: &[],
            resolved: &[],
            ..full
        };
        system::nft(&ruleset::generate(&bare))
            .map_err(|error| format!("nftables refused the rules: {error}"))
    }

    fn open(&mut self, policy: &Policy, resolved: &[Resolved]) -> Result<(), String> {
        let commands = ruleset::add_resolved(policy, resolved);
        if commands.is_empty() {
            return Ok(());
        }
        system::nft(&commands)
    }

    fn enforcing(&self, policy: &Policy) -> bool {
        system::table_loaded(!policy.apps.is_empty())
    }

    fn known(&self) -> usize {
        self.cgroups.len()
    }
}

impl State<Nftables> {
    /// The verdict for a queued packet from a cgroup the table did not know; the cgroup is
    /// added to the table so its next packets do not wait.
    fn classify(&mut self, cgroup: Cgroup, flow: &packet::Flow) -> bool {
        if let Some(commands) = ruleset::add_cgroup(&self.policy, &cgroup)
            && let Err(error) = system::nft(&commands)
        {
            tracing::debug!(%error, path = %cgroup.path, "firewall.cgroup.add_failed");
        }
        let found = self
            .policy
            .lookup(&cgroup.app_ids, cgroup.executable.as_deref())
            .map(|(index, app)| (index, app.app.clone()));
        self.enforcer.cgroups.insert(cgroup.path.clone(), cgroup);
        let (index, app) = found.unzip();
        let verdict = self.policy.verdict(&Connection {
            app,
            destination: flow.destination,
            domain: self.domain(flow.destination),
            path: Scope::Internet,
            network: None,
        });
        if let (false, Some(index), Some(reason)) = (verdict.allow, index, verdict.reason) {
            self.blocked(index, flow.destination, reason);
        }
        verdict.allow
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
        if let (Some(index), Some((flow, _))) = (index, packet::parse(payload)) {
            self.blocked(index, flow.destination, reason);
        }
    }
}

pub fn run(options: Options) -> Result<(), String> {
    system::requirements(&options.cgroup_root)?;
    let group = Group::from_name(&options.group)
        .ok()
        .flatten()
        .map(|group| group.gid);
    if group.is_none() {
        tracing::warn!(group = %options.group, "firewall.group.missing");
    }
    let directory = &options.firewall.state;
    fs::create_dir_all(directory).map_err(|error| format!("{}: {error}", directory.display()))?;

    // The queues and the log group are bound before the table exists, so no packet waits in a
    // queue nobody reads.
    let classify = Queue::open(CLASSIFY_QUEUE, 256, OWNER)
        .map_err(|error| format!("cannot bind queue {CLASSIFY_QUEUE}: {error}"))?;
    let dns = Queue::open(DNS_QUEUE, 0xffff, FAIL_OPEN)
        .map_err(|error| format!("cannot bind queue {DNS_QUEUE}: {error}"))?;
    let log = Log::open(LOG_GROUP, 128)
        .map_err(|error| format!("cannot bind log group {LOG_GROUP}: {error}"))?;

    let socket = options.socket;
    let nftables = Nftables {
        cgroup_root: options.cgroup_root,
        cgroups: HashMap::new(),
        routes: system::routes(),
        uid_min: system::uid_min(),
    };
    let state = State::open(options.firewall, nftables)?;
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

/// Rolls back unconfirmed remote changes, puts back rules that are gone, follows route changes, saves Activity and forgets
/// cgroups that are gone.
fn timer_loop(shared: &Shared) -> io::Result<()> {
    let mut tick: u64 = 0;
    loop {
        thread::sleep(Duration::from_secs(1));
        tick += 1;
        let mut state = lock(shared);
        state.expire();
        if tick.is_multiple_of(5) {
            state.restore();
        }
        if tick.is_multiple_of(15) {
            let routes = system::routes();
            if routes != state.enforcer.routes {
                state.enforcer.routes = routes;
                if let Err(error) = state.load() {
                    tracing::error!(%error, "firewall.routes.reload_failed");
                }
            }
            state.enforcer.forget_gone();
            state.forget_expired();
        }
        if tick.is_multiple_of(60) {
            state.save_activity();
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
