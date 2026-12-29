//! The filters of the Windows Filtering Platform for a policy (ADR-009). Everything ZTNET
//! enforces on Windows is decided here, without a call to Windows, so the shared test vectors
//! check it on every system.
//!
//! The heaviest matching filter decides: what is always open, then an app's own sites, then its
//! block. An app without a rule matches no filter, and without a rule that blocks there is none.

use std::net::IpAddr;

use ztnet_windows::{Action, Condition, Direction, Filter};

use crate::rules::{App, Mode, Network, Policy, Reason};
use crate::state::{Resolved, Routes, TAILNET};

const ALWAYS: u8 = 10;
const SITE: u8 = 5;
const BLOCK: u8 = 1;
const DNS: u16 = 53;
/// Link-local, multicast and broadcast: they never leave the local network.
const LOCAL: [&str; 5] = [
    "169.254.0.0/16",
    "224.0.0.0/4",
    "255.255.255.255/32",
    "fe80::/10",
    "ff00::/8",
];

/// The names the platform knows each app's programs by, in the order of the policy.
pub type Programs = Vec<Vec<Vec<u8>>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planned {
    pub filter: Filter,
    /// The app a block is about, for Activity.
    pub blocks: Option<(usize, Reason)>,
}

/// The apps that have both a rule that blocks and a program to block.
fn restricted<'a>(
    policy: &'a Policy,
    programs: &'a Programs,
) -> impl Iterator<Item = (usize, &'a App, Vec<Condition>)> {
    let restricted = policy.apps.iter().zip(programs).enumerate();
    restricted
        // Without a program the filter would hold for every app.
        .filter(|(_, (app, programs))| app.mode != Mode::Allow && !programs.is_empty())
        .map(|(index, (app, programs))| {
            let conditions = programs.iter().cloned().map(Condition::App).collect();
            (index, app, conditions)
        })
}

/// The filters for the rules and for what is always open.
pub fn filters(policy: &Policy, routes: &Routes, programs: &Programs) -> Vec<Planned> {
    let mut planned = Vec::new();
    for (index, app, conditions) in restricted(policy, programs) {
        for ipv4 in [true, false] {
            let sites = remotes(app.networks.iter(), ipv4);
            for direction in [Direction::Outbound, Direction::Inbound] {
                let filter = |action, weight, conditions| Filter {
                    name: format!("ZTNET: {}", app.app),
                    ipv4,
                    direction,
                    action,
                    weight,
                    conditions,
                };
                if let Some(sites) = &sites {
                    planned.push(Planned {
                        filter: filter(
                            Action::Permit,
                            SITE,
                            [conditions.clone(), sites.clone()].concat(),
                        ),
                        blocks: None,
                    });
                }
                let reason = match app.mode {
                    Mode::Limit => Reason::Sites,
                    #[cfg(target_os = "linux")]
                    Mode::Except => Reason::Except,
                    Mode::Allow | Mode::Block => Reason::App,
                };
                planned.push(Planned {
                    filter: filter(Action::Block, BLOCK, conditions.clone()),
                    blocks: Some((index, reason)),
                });
            }
        }
    }
    if !planned.is_empty() {
        planned.extend(always_open(routes).into_iter().map(|filter| Planned {
            filter,
            blocks: None,
        }));
    }
    planned
}

fn always_open(routes: &Routes) -> Vec<Filter> {
    let fixed: Vec<Network> = TAILNET
        .iter()
        .chain(&LOCAL)
        .filter_map(|text| Network::parse(text))
        .collect();
    let mut filters = Vec::new();
    for ipv4 in [true, false] {
        for direction in [Direction::Outbound, Direction::Inbound] {
            let mut open = |name: &str, conditions| {
                filters.push(Filter {
                    name: format!("ZTNET: {name}"),
                    ipv4,
                    direction,
                    action: Action::Permit,
                    weight: ALWAYS,
                    conditions,
                });
            };
            open("this computer", vec![Condition::Loopback]);
            open("Windows services", vec![Condition::ServiceAccount]);
            let near = fixed.iter().chain(&routes.tailnet).chain(&routes.lan);
            if let Some(near) = remotes(near, ipv4) {
                open("private and local network", near);
            }
            if direction == Direction::Outbound {
                open("DNS", vec![Condition::RemotePort(DNS)]);
            }
        }
    }
    filters
}

/// Conditions for the networks of one family, or None when there is none. A network that is the
/// whole internet is no condition at all.
fn remotes<'a>(networks: impl Iterator<Item = &'a Network>, ipv4: bool) -> Option<Vec<Condition>> {
    let networks: Vec<&Network> = networks
        .filter(|network| network.is_ipv4() == ipv4)
        .collect();
    if networks.is_empty() {
        return None;
    }
    if networks.iter().any(|network| network.prefix == 0) {
        return Some(Vec::new());
    }
    let remote = |network: &&Network| Condition::Remote(network.address, network.prefix);
    Some(networks.iter().map(remote).collect())
}

/// The filters that open the addresses of listed domains.
pub fn opened(policy: &Policy, programs: &Programs, resolved: &[Resolved]) -> Vec<Filter> {
    let mut filters = Vec::new();
    for (_, app, conditions) in restricted(policy, programs) {
        for entry in resolved.iter().filter(|entry| app.lists(&entry.domain)) {
            for direction in [Direction::Outbound, Direction::Inbound] {
                let mut conditions = conditions.clone();
                conditions.push(whole(entry.address));
                filters.push(Filter {
                    name: format!("ZTNET: {} for {}", entry.domain, app.app),
                    ipv4: entry.address.is_ipv4(),
                    direction,
                    action: Action::Permit,
                    weight: SITE,
                    conditions,
                });
            }
        }
    }
    filters
}

fn whole(address: IpAddr) -> Condition {
    Condition::Remote(address, if address.is_ipv4() { 32 } else { 128 })
}

#[cfg(test)]
mod tests {
    use std::mem::discriminant;

    use serde::Deserialize;

    use super::*;
    use crate::rules::Rules;
    use crate::verdict::{Connection, Scope, Verdict, vectors};

    #[derive(Clone, Copy)]
    struct Attempt<'a> {
        program: &'a [u8],
        remote: IpAddr,
        port: u16,
        service: bool,
        loopback: bool,
        direction: Direction,
    }

    /// What the platform does with filters: conditions of one kind are alternatives, all kinds
    /// must hold, and the heaviest filter decides.
    fn decide<'a>(filters: &'a [Planned], attempt: Attempt<'_>) -> Option<&'a Planned> {
        let holds = |condition: &Condition| match condition {
            Condition::App(id) => id == attempt.program,
            Condition::Remote(address, prefix) => Network::parse(&format!("{address}/{prefix}"))
                .is_some_and(|network| network.contains(attempt.remote)),
            Condition::RemotePort(port) => *port == attempt.port,
            Condition::Loopback => attempt.loopback,
            Condition::ServiceAccount => attempt.service,
        };
        filters
            .iter()
            .filter(|planned| {
                let filter = &planned.filter;
                filter.ipv4 == attempt.remote.is_ipv4()
                    && filter.direction == attempt.direction
                    && filter.conditions.iter().all(|one| {
                        filter
                            .conditions
                            .iter()
                            .filter(|other| discriminant(*other) == discriminant(one))
                            .any(holds)
                    })
            })
            .max_by_key(|planned| planned.filter.weight)
    }

    /// Each app's program is known by the app's name.
    fn programs(policy: &Policy) -> Programs {
        let name = |app: &App| vec![app.app.clone().into_bytes()];
        policy.apps.iter().map(name).collect()
    }

    fn policy(json: &str) -> Policy {
        let rules: Rules = serde_json::from_str(json).expect("rules");
        rules.validate().expect("valid")
    }

    fn routes() -> Routes {
        Routes {
            tailnet: vec![Network::parse("10.20.0.0/16").expect("network")],
            lan: vec![Network::parse("192.168.1.0/24").expect("network")],
        }
    }

    #[test]
    fn follows_the_shared_vectors() {
        #[derive(Deserialize)]
        struct Case {
            name: String,
            connection: Connection,
            expect: Verdict,
        }
        #[derive(Deserialize)]
        struct Vectors {
            rules: Rules,
            cases: Vec<Case>,
        }
        let vectors: Vectors = serde_json::from_str(&vectors()).expect("vectors");
        let policy = vectors.rules.validate().expect("valid");
        let programs = programs(&policy);
        for case in vectors.cases {
            // Phones only.
            if case.expect.reason == Some(Reason::Network) {
                continue;
            }
            let connection = &case.connection;
            let mut all = filters(&policy, &routes(), &programs);
            if let Some(domain) = &connection.domain {
                let entry = Resolved {
                    address: connection.destination,
                    domain: domain.clone(),
                    seconds: 60,
                };
                let opened = opened(&policy, &programs, &[entry]);
                all.extend(opened.into_iter().map(|filter| Planned {
                    filter,
                    blocks: None,
                }));
            }
            for direction in [Direction::Outbound, Direction::Inbound] {
                // An answer from a DNS server belongs to the question.
                if connection.path == Scope::Dns && direction == Direction::Inbound {
                    continue;
                }
                let decided = decide(
                    &all,
                    Attempt {
                        program: connection.app.as_deref().unwrap_or("system").as_bytes(),
                        remote: connection.destination,
                        port: if connection.path == Scope::Dns {
                            53
                        } else {
                            443
                        },
                        service: false,
                        loopback: false,
                        direction,
                    },
                );
                let reason = decided
                    .and_then(|planned| planned.blocks)
                    .map(|(_, why)| why);
                assert_eq!(reason, case.expect.reason, "{}", case.name);
            }
        }
    }

    #[test]
    fn keeps_open_what_is_always_open() {
        let policy = policy(r#"{"apps":[{"app":"game","mode":"block"}]}"#);
        let all = filters(&policy, &routes(), &programs(&policy));
        let attempt = |remote: &str| Attempt {
            program: b"game",
            remote: remote.parse().expect("address"),
            port: 443,
            service: false,
            loopback: false,
            direction: Direction::Outbound,
        };
        let open = |attempt| decide(&all, attempt).is_none_or(|planned| planned.blocks.is_none());
        for address in [
            "100.64.0.1",
            "fd7a:115c:a1e0::1",
            "10.20.3.4",
            "192.168.1.7",
            "169.254.1.1",
            "224.0.0.251",
            "255.255.255.255",
            "fe80::1",
            "ff02::fb",
        ] {
            assert!(open(attempt(address)), "{address}");
        }
        for address in ["198.51.100.1", "192.168.2.7", "2001:db8::1"] {
            assert!(!open(attempt(address)), "{address}");
        }
        let service = Attempt {
            service: true,
            ..attempt("198.51.100.1")
        };
        assert!(open(service));
        let loopback = Attempt {
            loopback: true,
            ..attempt("127.0.0.1")
        };
        assert!(open(loopback));
    }

    #[test]
    fn a_rule_without_a_program_holds_for_nothing() {
        let policy =
            policy(r#"{"apps":[{"app":"gone","mode":"block"},{"app":"open","mode":"allow"}]}"#);
        let programs = vec![Vec::new(), vec![b"open".to_vec()]];
        assert!(filters(&policy, &routes(), &programs).is_empty());
    }

    #[test]
    fn the_whole_internet_is_a_site() {
        let policy = policy(r#"{"apps":[{"app":"a","mode":"limit","sites":["0.0.0.0/0"]}]}"#);
        let all = filters(&policy, &Routes::default(), &programs(&policy));
        let attempt = |remote: &str| Attempt {
            program: b"a",
            remote: remote.parse().expect("address"),
            port: 443,
            service: false,
            loopback: false,
            direction: Direction::Outbound,
        };
        assert!(decide(&all, attempt("198.51.100.1")).is_some_and(|one| one.blocks.is_none()));
        assert!(decide(&all, attempt("2001:db8::1")).is_some_and(|one| one.blocks.is_some()));
    }
}
