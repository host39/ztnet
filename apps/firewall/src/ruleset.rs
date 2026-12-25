//! The nftables ruleset for a policy, as text for `nft -f`. The whole `inet ztnet` table is
//! replaced in one transaction; nothing outside it is touched (ADR-003).

use std::fmt::Write;
use std::net::IpAddr;

use crate::apps::{Cgroup, level, shared};
use crate::rules::{App, Mode, Network, Policy};
use crate::state::{MIN_TTL, Resolved, Routes, TAILNET};

pub const TABLE: &str = "inet ztnet";
/// Packets of user processes whose cgroup the table does not know yet; no `bypass`, so they
/// wait (and are dropped) while the helper is down.
pub const CLASSIFY_QUEUE: u16 = 0;
/// DNS answers; with `bypass`, so DNS keeps working while the helper is down.
pub const DNS_QUEUE: u16 = 1;
pub const LOG_GROUP: u16 = 1;
/// The cgroup levels the table matches on. A deeper cgroup is matched by its ancestor at the
/// deepest level.
pub const LEVELS: std::ops::RangeInclusive<usize> = 2..=10;
/// tailscaled's bypass mark: marked packets use the main routing table, not table 52 with the
/// exit node routes.
const BYPASS_MARK: &str = "0x00080000";
const MARK_MASK: &str = "0xff00ffff";

pub struct Inputs<'a> {
    pub policy: &'a Policy,
    pub routes: &'a Routes,
    pub cgroups: &'a [Cgroup],
    pub resolved: &'a [Resolved],
    /// The first user ID of people (`UID_MIN`); lower IDs are system services.
    pub uid_min: u32,
}

/// The cgroup path the table keys a cgroup on, and its level; `None` when nftables cannot
/// quote the path, or when other apps live below it: the table matches a cgroup by its
/// ancestors too, so an entry for `app.slice` would decide for every app.
pub fn key(path: &str) -> Option<(String, usize)> {
    if path.contains(['"', '\n', '\r', '\0']) || path.is_empty() || holds_units(path) {
        return None;
    }
    let depth = level(path);
    let deepest = *LEVELS.end();
    if depth < *LEVELS.start() {
        return None;
    }
    if depth <= deepest {
        return Some((path.to_string(), depth));
    }
    let ancestor: Vec<&str> = path
        .split('/')
        .filter(|part| !part.is_empty())
        .take(deepest)
        .collect();
    Some((ancestor.join("/"), deepest))
}

/// The key a cgroup gets under this policy. The programs in dbus-daemon's shared unit are told
/// apart only by their path, so with a rule for a path the unit stays out of the table and each
/// of its packets is decided by itself.
fn entry(policy: &Policy, path: &str) -> Option<(String, usize)> {
    if shared(path) && policy.apps.iter().any(|app| app.app.starts_with('/')) {
        return None;
    }
    key(path)
}

/// Whether a cgroup is one systemd puts other units in: a slice, or a user's service manager.
fn holds_units(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.ends_with(".slice") || (name.starts_with("user@") && name.ends_with(".service"))
}

/// The verdict a cgroup gets, and whether it skips the exit node.
pub fn verdict(policy: &Policy, cgroup: &Cgroup) -> (String, bool) {
    match policy.lookup(&cgroup.app_ids, cgroup.executable.as_deref()) {
        None => ("accept".into(), false),
        Some((_, app)) if app.mode == Mode::Allow => ("accept".into(), app.skip_exit),
        Some((index, app)) => (
            format!("jump app{index}"),
            app.skip_exit && app.mode == Mode::Limit,
        ),
    }
}

/// Commands that add one classified cgroup to a loaded table.
pub fn add_cgroup(policy: &Policy, cgroup: &Cgroup) -> Option<String> {
    let (path, level) = entry(policy, &cgroup.path)?;
    let (verdict, skip) = verdict(policy, cgroup);
    let mut text = format!("add element {TABLE} apps{level} {{ \"{path}\" : {verdict} }}\n");
    if skip && skips(policy) {
        let _ = writeln!(text, "add element {TABLE} skip{level} {{ \"{path}\" }}");
    }
    Some(text)
}

/// Commands that (re)add resolved addresses of `domain` to every app that lists it. An element
/// that exists keeps its old timeout on `add`, so it is added, deleted and added again.
pub fn add_resolved(policy: &Policy, resolved: &[Resolved]) -> String {
    let mut text = String::new();
    for (index, app) in policy.apps.iter().enumerate() {
        if app.mode != Mode::Limit {
            continue;
        }
        for entry in resolved.iter().filter(|entry| app.lists(&entry.domain)) {
            let set = format!("{TABLE} app{index}_dns{}", family(entry.address));
            let element = format!("{} timeout {}s", entry.address, entry.seconds.max(MIN_TTL));
            let _ = writeln!(text, "add element {set} {{ {element} }}");
            let _ = writeln!(text, "delete element {set} {{ {} }}", entry.address);
            let _ = writeln!(text, "add element {set} {{ {element} }}");
        }
    }
    text
}

fn family(address: IpAddr) -> u8 {
    if address.is_ipv4() { 4 } else { 6 }
}

fn needs_dns(policy: &Policy) -> bool {
    policy
        .apps
        .iter()
        .any(|app| app.mode == Mode::Limit && !app.domains.is_empty())
}

fn skips(policy: &Policy) -> bool {
    policy
        .apps
        .iter()
        .any(|app| app.skip_exit && app.mode != Mode::Block)
}

fn set(text: &mut String, name: &str, kind: &str, flags: &str, elements: &[String]) {
    let _ = write!(text, "\tset {name} {{\n\t\ttype {kind}\n");
    if !flags.is_empty() {
        let _ = writeln!(text, "\t\tflags {flags}");
    }
    if flags.contains("interval") {
        text.push_str("\t\tauto-merge\n");
    }
    if !elements.is_empty() {
        let _ = writeln!(text, "\t\telements = {{ {} }}", elements.join(", "));
    }
    text.push_str("\t}\n");
}

fn networks(list: &[Network], ipv4: bool) -> Vec<String> {
    list.iter()
        .filter(|network| network.is_ipv4() == ipv4)
        .map(ToString::to_string)
        .collect()
}

/// The whole table. It first creates the table, so the delete always finds one, then replaces
/// it; `nft -f` runs the file as one transaction.
pub fn generate(inputs: &Inputs<'_>) -> String {
    let policy = inputs.policy;
    let mut text = format!("table {TABLE}\ndelete table {TABLE}\ntable {TABLE} {{\n");
    if policy.apps.is_empty() {
        text.push_str("}\n");
        return text;
    }
    let mut tailnet: Vec<Network> = TAILNET
        .iter()
        .filter_map(|text| Network::parse(text))
        .collect();
    tailnet.extend(inputs.routes.tailnet.iter().copied());
    set(
        &mut text,
        "tailnet4",
        "ipv4_addr",
        "interval",
        &networks(&tailnet, true),
    );
    set(
        &mut text,
        "tailnet6",
        "ipv6_addr",
        "interval",
        &networks(&tailnet, false),
    );
    set(
        &mut text,
        "lan4",
        "ipv4_addr",
        "interval",
        &networks(&inputs.routes.lan, true),
    );
    set(
        &mut text,
        "lan6",
        "ipv6_addr",
        "interval",
        &networks(&inputs.routes.lan, false),
    );

    let skipping = skips(policy);
    let mut maps: Vec<Vec<String>> = vec![Vec::new(); *LEVELS.end() + 1];
    let mut skipped: Vec<Vec<String>> = vec![Vec::new(); *LEVELS.end() + 1];
    for cgroup in inputs.cgroups {
        let Some((path, level)) = entry(policy, &cgroup.path) else {
            continue;
        };
        let (verdict, skip) = verdict(policy, cgroup);
        maps[level].push(format!("\"{path}\" : {verdict}"));
        if skip && skipping {
            skipped[level].push(format!("\"{path}\""));
        }
    }
    for level in LEVELS {
        maps[level].sort();
        maps[level].dedup_by(|a, b| a.split(" : ").next() == b.split(" : ").next());
        let _ = write!(text, "\tmap apps{level} {{\n\t\ttype cgroupsv2 : verdict\n");
        if !maps[level].is_empty() {
            let _ = writeln!(text, "\t\telements = {{ {} }}", maps[level].join(", "));
        }
        text.push_str("\t}\n");
        if skipping {
            skipped[level].sort();
            skipped[level].dedup();
            set(
                &mut text,
                &format!("skip{level}"),
                "cgroupsv2",
                "",
                &skipped[level],
            );
        }
    }

    for (index, app) in policy.apps.iter().enumerate() {
        app_sets(&mut text, index, app, inputs.resolved);
    }
    for (index, app) in policy.apps.iter().enumerate() {
        app_chain(&mut text, index, app);
    }
    output_chain(&mut text, inputs.uid_min);
    if needs_dns(policy) {
        text.push_str(concat!(
            "\tchain dns {\n",
            "\t\ttype filter hook input priority filter; policy accept;\n",
            "\t\tct state != { established, untracked } accept\n",
            // A question of this device only: not an answer on a connection the other side opened.
            "\t\tct direction original accept\n",
            "\t\tudp sport 53 queue num 1 bypass\n",
            "\t\ttcp sport 53 queue num 1 bypass\n",
            "\t}\n",
        ));
    }
    if skipping {
        skip_chains(&mut text);
    }
    text.push_str("}\n");
    text
}

fn app_sets(text: &mut String, index: usize, app: &App, resolved: &[Resolved]) {
    if app.mode != Mode::Limit {
        return;
    }
    set(
        text,
        &format!("app{index}_net4"),
        "ipv4_addr",
        "interval",
        &networks(&app.networks, true),
    );
    set(
        text,
        &format!("app{index}_net6"),
        "ipv6_addr",
        "interval",
        &networks(&app.networks, false),
    );
    for ipv4 in [true, false] {
        let elements: Vec<String> = resolved
            .iter()
            .filter(|entry| entry.address.is_ipv4() == ipv4 && app.lists(&entry.domain))
            .map(|entry| format!("{} timeout {}s", entry.address, entry.seconds.max(MIN_TTL)))
            .collect();
        let (name, kind) = if ipv4 {
            ("dns4", "ipv4_addr")
        } else {
            ("dns6", "ipv6_addr")
        };
        set(
            text,
            &format!("app{index}_{name}"),
            kind,
            "timeout",
            &elements,
        );
    }
}

fn app_chain(text: &mut String, index: usize, app: &App) {
    let reason = match app.mode {
        Mode::Allow => return,
        Mode::Block => "app",
        Mode::Limit => "sites",
    };
    let _ = writeln!(text, "\tchain app{index} {{");
    if app.mode == Mode::Limit {
        for name in ["net4", "dns4"] {
            let _ = writeln!(text, "\t\tip daddr @app{index}_{name} accept");
        }
        for name in ["net6", "dns6"] {
            let _ = writeln!(text, "\t\tip6 daddr @app{index}_{name} accept");
        }
    }
    let _ = writeln!(
        text,
        "\t\tlimit rate 20/second burst 50 packets log prefix \"ztnet {index} {reason}\" group {LOG_GROUP}"
    );
    text.push_str("\t\tdrop\n\t}\n");
}

/// The filter: always-open traffic first, then each cgroup level's verdict map, then the queue
/// for user processes in cgroups the table does not know yet.
fn output_chain(text: &mut String, uid_min: u32) {
    text.push_str(concat!(
        "\tchain output {\n",
        "\t\ttype filter hook output priority filter; policy accept;\n",
        "\t\toifname \"lo\" accept\n",
    ));
    let _ = writeln!(text, "\t\tmeta skuid < {uid_min} accept");
    text.push_str(concat!(
        "\t\tmeta l4proto { tcp, udp } th dport 53 accept\n",
        "\t\tudp dport { 67, 547 } accept\n",
        "\t\ticmpv6 type { nd-router-solicit, nd-router-advert, nd-neighbor-solicit, nd-neighbor-advert, nd-redirect, mld2-listener-report } accept\n",
        "\t\tip daddr @tailnet4 accept\n",
        "\t\tip6 daddr @tailnet6 accept\n",
        "\t\tip daddr @lan4 accept\n",
        "\t\tip6 daddr @lan6 accept\n",
        "\t\tip6 daddr fe80::/10 accept\n",
        "\t\tip daddr { 224.0.0.0/4, 255.255.255.255 } accept\n",
        "\t\tip6 daddr ff00::/8 accept\n",
    ));
    for level in LEVELS.rev() {
        let _ = writeln!(text, "\t\tsocket cgroupv2 level {level} vmap @apps{level}");
    }
    let _ = writeln!(
        text,
        "\t\tmeta skuid >= {uid_min} queue num {CLASSIFY_QUEUE}"
    );
    text.push_str("\t}\n");
}

/// Skip Exit Node: mark the app's internet packets with tailscaled's bypass mark so they are
/// routed by the main table, and give them the outgoing interface's address instead of the
/// tailnet address the socket picked while the exit node route was in place.
fn skip_chains(text: &mut String) {
    text.push_str(concat!(
        "\tchain route {\n",
        "\t\ttype route hook output priority mangle; policy accept;\n",
        "\t\tip daddr @tailnet4 return\n",
        "\t\tip6 daddr @tailnet6 return\n",
        "\t\tip daddr @lan4 return\n",
        "\t\tip6 daddr @lan6 return\n",
    ));
    for level in LEVELS.rev() {
        let _ = writeln!(
            text,
            "\t\tsocket cgroupv2 level {level} @skip{level} meta mark set meta mark & {MARK_MASK} | {BYPASS_MARK}"
        );
    }
    text.push_str("\t}\n");
    let _ = write!(
        text,
        concat!(
            "\tchain postrouting {{\n",
            "\t\ttype nat hook postrouting priority srcnat; policy accept;\n",
            "\t\tmeta mark & 0x00ff0000 == {mark} oifname != \"tailscale*\" ip saddr 100.64.0.0/10 masquerade\n",
            "\t\tmeta mark & 0x00ff0000 == {mark} oifname != \"tailscale*\" ip6 saddr fd7a:115c:a1e0::/48 masquerade\n",
            "\t}}\n",
        ),
        mark = BYPASS_MARK,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Rules;

    fn policy(json: &str) -> Policy {
        serde_json::from_str::<Rules>(json)
            .expect("document")
            .validate()
            .expect("valid")
    }

    fn cgroup(path: &str, app_id: Option<&str>, executable: Option<&str>) -> Cgroup {
        Cgroup {
            path: path.into(),
            app_ids: app_id.map(Into::into).into_iter().collect(),
            executable: executable.map(Into::into),
        }
    }

    const APP: &str = "user.slice/user-1000.slice/user@1000.service/app.slice";

    #[test]
    fn an_empty_policy_leaves_an_empty_table() {
        let text = generate(&Inputs {
            policy: &Policy::default(),
            routes: &Routes::default(),
            cgroups: &[],
            resolved: &[],
            uid_min: 1000,
        });
        assert_eq!(
            text,
            "table inet ztnet\ndelete table inet ztnet\ntable inet ztnet {\n}\n"
        );
    }

    #[test]
    fn blocks_limits_and_skips() {
        let policy = policy(
            r#"{"apps":[
                {"app":"firefox","mode":"limit","sites":["example.com","192.0.2.0/24"],"skip_exit":true},
                {"app":"/usr/bin/curl","mode":"block"},
                {"app":"thunderbird","mode":"allow"}]}"#,
        );
        let routes = Routes {
            tailnet: vec![Network::parse("10.20.0.0/16").expect("net")],
            lan: vec![Network::parse("192.168.1.0/24").expect("net")],
        };
        let cgroups = [
            cgroup(
                &format!("{APP}/app-gnome-firefox-1.scope"),
                Some("firefox"),
                Some("/usr/lib/firefox/firefox"),
            ),
            cgroup(
                "user.slice/user-1000.slice/session-2.scope",
                None,
                Some("/usr/bin/curl"),
            ),
            cgroup(
                &format!("{APP}/app-gnome-thunderbird-1.scope"),
                Some("thunderbird"),
                None,
            ),
        ];
        let resolved = [
            Resolved {
                address: "198.51.100.7".parse().expect("ip"),
                domain: "www.example.com".into(),
                seconds: 5,
            },
            Resolved {
                address: "203.0.113.9".parse().expect("ip"),
                domain: "other.org".into(),
                seconds: 500,
            },
        ];
        let text = generate(&Inputs {
            policy: &policy,
            routes: &routes,
            cgroups: &cgroups,
            resolved: &resolved,
            uid_min: 1000,
        });
        assert!(
            text.contains("elements = { 100.64.0.0/10, 10.20.0.0/16 }"),
            "{text}"
        );
        assert!(text.contains("elements = { 192.168.1.0/24 }"));
        assert!(text.contains(&format!("elements = {{ \"{APP}/app-gnome-firefox-1.scope\" : jump app0, \"{APP}/app-gnome-thunderbird-1.scope\" : accept }}")));
        assert!(
            text.contains(
                "elements = { \"user.slice/user-1000.slice/session-2.scope\" : jump app1 }"
            )
        );
        assert!(text.contains("set skip5 {\n\t\ttype cgroupsv2\n\t\telements = { \"user.slice/user-1000.slice/user@1000.service/app.slice/app-gnome-firefox-1.scope\" }"));
        assert!(text.contains("set app0_dns4 {\n\t\ttype ipv4_addr\n\t\tflags timeout\n\t\telements = { 198.51.100.7 timeout 60s }"));
        assert!(!text.contains("203.0.113.9"));
        assert!(text.contains("set app0_net4 {\n\t\ttype ipv4_addr\n\t\tflags interval\n\t\tauto-merge\n\t\telements = { 192.0.2.0/24 }"));
        assert!(text.contains("log prefix \"ztnet 1 app\" group 1\n\t\tdrop"));
        assert!(text.contains("log prefix \"ztnet 0 sites\" group 1"));
        assert!(!text.contains("chain app2"));
        assert!(text.contains("ct direction original accept\n\t\tudp sport 53"));
        assert!(text.contains("meta skuid >= 1000 queue num 0\n"));
        assert!(text.contains("chain route {"));
        assert!(text.contains("chain postrouting {"));
    }

    #[test]
    fn a_shared_unit_is_in_the_table_only_without_rules_for_paths() {
        let unit = "user.slice/user-1000.slice/user@1000.service/app.slice/dbus.service";
        let shared = cgroup(unit, None, None);
        let by_id = policy(r#"{"apps":[{"app":"org.example.App","mode":"block"}]}"#);
        assert!(add_cgroup(&by_id, &shared).is_some());
        let by_path = policy(r#"{"apps":[{"app":"/usr/bin/curl","mode":"block"}]}"#);
        assert_eq!(add_cgroup(&by_path, &shared), None);
    }

    #[test]
    fn deep_cgroups_use_their_ancestor() {
        let deep = "a/b/c/d/e/f/g/h/i/j/k/l";
        assert_eq!(key(deep), Some(("a/b/c/d/e/f/g/h/i/j".into(), 10)));
        assert_eq!(key("user.slice"), None);
        assert_eq!(key("a/b\"c"), None);
        // An entry for one of these would decide for every app below it.
        assert_eq!(key(APP), None);
        assert_eq!(key("user.slice/user-1000.slice/user@1000.service"), None);
        let policy = policy(r#"{"apps":[{"app":"/usr/bin/curl","mode":"block"}]}"#);
        let added = add_cgroup(
            &policy,
            &cgroup(
                "user.slice/user-1000.slice/session-2.scope",
                None,
                Some("/usr/bin/curl"),
            ),
        );
        assert_eq!(
            added.as_deref(),
            Some(
                "add element inet ztnet apps3 { \"user.slice/user-1000.slice/session-2.scope\" : jump app0 }\n"
            )
        );
    }

    #[test]
    fn resolved_addresses_reach_listing_apps() {
        let policy = policy(
            r#"{"apps":[{"app":"a","mode":"block"},{"app":"b","mode":"limit","sites":["example.com"]}]}"#,
        );
        let resolved = [Resolved {
            address: "2001:db8::1".parse().expect("ip"),
            domain: "example.com".into(),
            seconds: 300,
        }];
        assert_eq!(
            add_resolved(&policy, &resolved),
            "add element inet ztnet app1_dns6 { 2001:db8::1 timeout 300s }\n\
             delete element inet ztnet app1_dns6 { 2001:db8::1 }\n\
             add element inet ztnet app1_dns6 { 2001:db8::1 timeout 300s }\n"
        );
    }
}
