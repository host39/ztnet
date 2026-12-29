use std::collections::{HashMap, HashSet};
use std::io;

use ztnet_windows::{Engine, Filter, Lifetime, app_id};

use crate::plan::{self, Planned, Programs};
use crate::rules::{Network, Policy, Reason};
use crate::state::{Enforcer, Resolved, Routes, local_size};
use crate::windows::programs;

const TAILSCALE: &str = "Tailscale";
/// A route to more than this is a way to the internet, not a route of the tailnet or the LAN.
const WIDEST: (u8, u8) = (8, 16);

/// ZTNET's filters in the Windows Filtering Platform. The rules stay in force while the service
/// is down, over a crash and over a restart of Windows. What opens the addresses of listed
/// domains goes away with the service, so the listed sites close and nothing else opens.
pub struct Filters {
    rules: Engine,
    sites: Engine,
    programs: Programs,
    /// None until the first load, because the filters of an earlier run are still there.
    planned: Option<Vec<Planned>>,
    /// The numbers Windows gave the rule filters.
    ids: Vec<u64>,
    blocks: HashMap<u64, (usize, Reason)>,
    opened: HashMap<Filter, u64>,
}

impl Filters {
    pub fn new() -> io::Result<Self> {
        let rules = Engine::open(Lifetime::Persistent)?;
        rules.prepare()?;
        Ok(Self {
            rules,
            sites: Engine::open(Lifetime::Session)?,
            programs: Programs::new(),
            planned: None,
            ids: Vec::new(),
            blocks: HashMap::new(),
            opened: HashMap::new(),
        })
    }

    /// The app a filter blocked, and why. None for the filters of others.
    pub fn blocked(&self, filter: u64) -> Option<(usize, Reason)> {
        self.blocks.get(&filter).copied()
    }

    /// Whether every rule filter is still there; something else can remove them.
    fn intact(&self) -> bool {
        self.rules.prepared() && self.ids.iter().all(|id| self.rules.holds(*id))
    }

    fn add_sites(&mut self, wanted: &[Filter]) -> io::Result<()> {
        self.opened.retain(|_, id| self.sites.holds(*id));
        let missing: Vec<&Filter> = wanted
            .iter()
            .filter(|filter| !self.opened.contains_key(filter))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        let added = self.sites.transaction(|engine| {
            let add = |filter: &&Filter| engine.add(filter).map(|id| ((*filter).clone(), id));
            missing.iter().map(add).collect::<io::Result<Vec<_>>>()
        })?;
        self.opened.extend(added);
        Ok(())
    }

    fn drop_sites(&mut self, wanted: &[Filter]) -> io::Result<()> {
        let wanted: HashSet<&Filter> = wanted.iter().collect();
        let stale: Vec<Filter> = self
            .opened
            .keys()
            .filter(|filter| !wanted.contains(filter))
            .cloned()
            .collect();
        for filter in stale {
            if let Some(id) = self.opened.get(&filter) {
                self.sites.delete(*id)?;
            }
            self.opened.remove(&filter);
        }
        Ok(())
    }

    fn swap_rules(&mut self, planned: Vec<Planned>) -> io::Result<()> {
        let (ids, blocks) = self.rules.transaction(|engine| {
            engine.clear()?;
            let mut ids = Vec::new();
            let mut blocks = HashMap::new();
            for one in &planned {
                let id = engine.add(&one.filter)?;
                ids.push(id);
                if let Some(block) = one.blocks {
                    blocks.insert(id, block);
                }
            }
            Ok((ids, blocks))
        })?;
        self.ids = ids;
        self.blocks = blocks;
        self.planned = Some(planned);
        Ok(())
    }
}

impl Enforcer for Filters {
    /// Also looks for programs and routes that are new. Sites open before the rules change and
    /// close after it, so an open connection to one that stays is not cut.
    fn load(&mut self, policy: &Policy, resolved: &[Resolved]) -> Result<(), String> {
        let programs = policy.apps.iter().map(|app| ids(&app.app)).collect();
        let planned = plan::filters(policy, &routes(), &programs);
        let sites = plan::opened(policy, &programs, resolved);
        let change = || {
            // Sites need the sublayer too, so it comes back before them.
            self.rules.prepare()?;
            self.add_sites(&sites)?;
            if self.planned.as_ref() != Some(&planned) || !self.intact() {
                self.swap_rules(planned)?;
            }
            self.drop_sites(&sites)
        };
        change().map_err(|error| format!("Windows refused the rules: {error}"))?;
        self.programs = programs;
        Ok(())
    }

    fn open(&mut self, policy: &Policy, resolved: &[Resolved]) -> Result<(), String> {
        self.add_sites(&plan::opened(policy, &self.programs, resolved))
            .map_err(|error| error.to_string())
    }

    fn enforcing(&self, _policy: &Policy) -> bool {
        self.intact()
    }

    fn known(&self) -> usize {
        self.programs.iter().map(Vec::len).sum()
    }
}

fn ids(app: &str) -> Vec<Vec<u8>> {
    let mut ids: Vec<Vec<u8>> = programs::of(app)
        .iter()
        .filter_map(|program| {
            app_id(program)
                .inspect_err(|error| {
                    tracing::warn!(%error, program = %program.display(), "firewall.program.unnamed");
                })
                .ok()
        })
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// The tailnet's accepted routes and the networks this computer is connected to.
fn routes() -> Routes {
    let mut routes = Routes::default();
    let all = ztnet_windows::routes()
        .inspect_err(|error| tracing::warn!(%error, "firewall.routes.unknown"))
        .unwrap_or_default();
    for route in all {
        let Some(network) = Network::parse(&format!("{}/{}", route.destination, route.prefix))
        else {
            continue;
        };
        let widest = if network.is_ipv4() {
            WIDEST.0
        } else {
            WIDEST.1
        };
        if network.prefix < widest || network.address.is_multicast() {
            continue;
        }
        if route.interface == TAILSCALE {
            routes.tailnet.push(network);
        } else if route.gateway.is_none() && route.own && route.physical && local_size(&network) {
            routes.lan.push(network);
        }
    }
    for list in [&mut routes.tailnet, &mut routes.lan] {
        list.sort_by_key(|network| (network.address, network.prefix));
        list.dedup();
    }
    routes
}
