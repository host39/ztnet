# The Firewall on Linux

The `ztnet` package (#27) carries the firewall helper, `ztnet-firewalld` (#32). It enforces per-app rules with one nftables table and never asks a person to touch UFW, firewalld, nftables or iptables. The design and its reasons are [ADR-003](adr/003-firewall-enforcement.md). The desktop app ([desktop.md](desktop.md)) has the screens and uses the local API below. Windows has the same rules and commands with another mechanism ([windows.md](windows.md)).

## Rules

Each app has one of three modes. An app without a rule is allowed.

| Mode | Command | Effect |
| --- | --- | --- |
| Allow Everything | `ztnet firewall allow <app>` | The app reaches everything |
| Block Everything | `ztnet firewall block <app>` | The app loses the internet; the LAN, the tailnet and DNS stay open |
| Only These Sites | `ztnet firewall limit <app> <site>...` | The app reaches the listed domains (with their subdomains) and CIDRs, and the LAN, the tailnet and DNS |

`--skip-exit` on `allow` or `limit` sends the app's internet traffic outside the exit node. `<app>` is a desktop application ID (the `.desktop` file name without the suffix, such as `org.mozilla.firefox` or `firefox`) or an absolute executable path: the real file, not a link to it. For an AppImage that is the path of the `.AppImage` file; a new version under another file name needs its rule again.

| Command | Does |
| --- | --- |
| `ztnet firewall status` | Whether the table is loaded and the rules file is sound, how many apps have rules, and a change waiting for confirmation |
| `ztnet firewall on`, `ztnet firewall off` | Turns the whole firewall on or off; off keeps the rules and blocks nothing, also after a restart |
| `ztnet firewall list` | The rule document |
| `ztnet firewall reset <app>` | Removes the app's rule |
| `ztnet firewall set <file\|->` | Replaces all rules with a rule document |
| `ztnet firewall confirm` | Keeps a change made from a remote session |
| `ztnet firewall activity` | Blocked attempts, most recent first |
| `ztnet firewall run <app> -- <command>...` | Starts a command as `<app>`, so the app's rule applies to it |

Desktop environments start each app in its own systemd unit, which is how the helper tells apps apart. Programs started from a terminal share the terminal's unit and so its rule; `ztnet firewall run` starts a program in a unit of its own.

### The Rule Document

`/etc/ztnet/firewall.json`, root-owned and written only by the helper. Linux and Android share the format; `networks` (Wi-Fi and mobile data) is Android only and has no effect on Linux.

```json
{
  "apps": [
    { "app": "org.mozilla.firefox", "mode": "limit", "sites": ["example.com", "192.0.2.0/24"] },
    { "app": "/usr/bin/curl", "mode": "block" },
    { "app": "org.example.Chat", "mode": "allow", "skip_exit": true }
  ]
}
```

A document is validated before anything is applied: unknown fields, an unknown mode, a `limit` rule without sites, sites on another mode, an invalid domain or CIDR, and a second rule for the same app are refused, and the rules in force stay. [`spec/firewall/vectors.json`](../spec/firewall/vectors.json) holds connections and the verdict each must get; the Rust tests check it, and Android (#33) checks the same file.

## Who Can Change Rules

The CLI and the desktop app talk to the helper on `/run/ztnet/firewall.sock`. The socket is `0660` with the `ztnet` group, and the helper checks the caller with `SO_PEERCRED`: root and members of `ztnet` are accepted, everyone else is refused. The package creates the group and adds the user who installed it with `sudo`; add others with `sudo usermod -aG ztnet <user>` (they sign in again for it to apply).

A change from a caller without a local session (an SSH login as logind reports it, or a process outside any session) applies at once but is undone after 60 seconds unless `ztnet firewall confirm` arrives, so a rule cannot lock a remote administrator out. Only a confirmed change is written to the rule document. A change made at the device (a seat session, or a desktop app of a user with one) is saved at once. It builds on the saved rules and drops a change that still waits, whose confirmation then says so. The rule document is readable by root and the `ztnet` group only.

## How It Works

The helper owns `table inet ztnet` and replaces it as a whole with one `nft -f` transaction. It never reads or changes another table, so tailscaled's own rules, UFW and firewalld keep working, and a drop in any of them stays a drop.

| Part of the table | Role |
| --- | --- |
| `chain output` | Accepts loopback, system services (user IDs below `UID_MIN` from `/etc/login.defs`), DNS, DHCP, IPv6 neighbor discovery, multicast, the tailnet and the LAN. Then a verdict map per cgroup level (`socket cgroupv2 level 2` to `10`) sends a known app's packets to its chain; a user process in a cgroup the table does not know yet goes to queue 0. A process directly in a slice or in a user's service manager is asked about for every packet, because an entry for those cgroups would also decide for every app below them |
| `chain app<n>` | One per Block Everything or Only These Sites rule: the app's sites, then a rate-limited `log group 1` entry and `drop` |
| `set tailnet4`, `tailnet6` | `100.64.0.0/10`, `fd7a:115c:a1e0::/48` and the routes tailscaled put in table 52 (peers and accepted subnet routes, not the exit node's default route) |
| `set lan4`, `lan6` | The local network, plus `fe80::/10`: the routes of the main table without a gateway that match the subnet of an address on their interface, and the on-link IPv6 prefixes a router announced, none wider than `/8` for IPv4 or `/48` for IPv6. Routes that a VPN adds do not count |
| `set app<n>_net4`, `_net6`, `_dns4`, `_dns6` | An Only These Sites app's CIDRs, and the addresses its domains resolved to, with the record's TTL (at least 60 seconds) as timeout |
| `chain dns` | DNS answers (UDP and TCP from port 53, only for connections this device opened) go to queue 1 with `bypass`, only while some app lists domains |
| `chain route`, `chain postrouting` | Skip Exit Node, only while some app uses it: tailscaled's bypass mark `0x80000` on the app's packets to anything but the tailnet and the LAN, so they use the main routing table instead of table 52, and masquerading for such packets that leave a non-Tailscale interface with a tailnet source address |

Queue 0 (classification). The helper finds the socket behind the packet in `/proc/net`, the process holding it in `/proc/<pid>/fd`, and that process's cgroup and executable. The application ID comes from the unit name below the user's `app.slice` (`app-<launcher>-<id>-<random>.scope`, `.service` or `.slice`). dbus-broker's units (`app-dbus-:1.2-<id>.slice`) name the app after its connection. snapd's units (`snap.<snap>.<app>-<uuid>.scope`) lead to the app through the `X-SnapInstanceName` and `X-SnapAppName` fields of the desktop files in `/var/lib/snapd/desktop/applications`. dbus-daemon starts the services that name no systemd unit in its own `dbus.service`, which many apps share: no ID is read there, and the desktop app marks such apps Not Covered. A rule for the program's path blocks them: while any rule names a path, the helper decides each packet from `dbus.service` by its program. Skip Exit Node does not apply to a program there, because the route is chosen by unit. The rule for the ID wins, then the rule for the executable. A program inside an AppImage runs from a mount with a new name at every start, so its `APPDIR` and `APPIMAGE` variables, or those of the process that started it, lead back to the AppImage's file. They count only while the executable lies in `APPDIR`, so a browser that an AppImage opens keeps its own rule. The helper adds the cgroup to the verdict map and answers the waiting packet, so only an app's first packet waits.

Queue 1 (domains). The helper reads each answer, takes every A and AAAA record of the answer section (CNAME chains included) for the asked name, and adds them to the sets of the apps that list that name, before the answer reaches the app.

Activity comes from the log group and from packets the helper drops itself: time, app, destination, the domain when an answer showed it, and the reason. Repeats are folded; at most 1000 entries and 7 days, in `/var/lib/ztnet/activity.json`, on the device only.

### Containers

| Container | Its internet traffic |
| --- | --- |
| Rootful Podman or Docker, on a bridge network | Forwarded, not sent by a program of this computer, so no rule applies |
| Rootless Podman | Sent by its network process (`pasta`), which runs as the person. The unit that process runs in decides: an app's unit when the app started the container, the terminal's when it was started there, its own service for a Quadlet container |
| Any, on the host's network | Like a program started on the host. A rule for a path also applies to a program with that path inside the container |

Containers without a rule are allowed. Rootless containers on one Podman network share one network process, so the firewall cannot tell them apart.

## Failure and Boot

- **Fail closed.** The table has no `owner` flag, so it stays in the kernel when the helper exits. Known apps keep their verdicts; a new app's packets wait in queue 0, which has no `bypass`, and are dropped until the helper is back; domain entries age out, so a limited app loses sites rather than gaining them. DNS keeps working (queue 1 has `bypass`). systemd restarts the helper after a second.
- **No rules, no queue.** With an empty rule document, or with the firewall off, the table is empty, so a helper that is down changes nothing.
- **Boot.** `ztnet-firewalld.service` runs before `network-pre.target`, so the saved rules are in place before any interface comes up. It also starts after `nftables.service`, whose configuration on Debian begins with `flush ruleset`. When something removes the table later, the helper loads it again within five seconds.
- **Damaged rules.** Every save also writes `firewall.good`, a copy of the rules. When `firewall.json` cannot be read, the copy holds and the window says so; without a readable copy no app is blocked. The next saved change repairs the file and keeps the damaged one as `firewall.broken`.
- **Requirements.** The unified cgroup v2 hierarchy at `/sys/fs/cgroup` and kernel 5.13 or later. The helper refuses to start, and says why, on anything else.
- **Uninstall.** Removing the package stops the helper and deletes `table inet ztnet`. Purging also deletes the rule document and Activity. The `ztnet` group stays, as Debian leaves system groups in place.

The service runs as root with its capabilities bounded to `CAP_NET_ADMIN` (nftables, the queues and the log group), and `CAP_DAC_READ_SEARCH` and `CAP_SYS_PTRACE` (finding which process of another user holds a socket), and with `ProtectSystem=strict`, `ProtectHome`, `NoNewPrivileges` and only `AF_UNIX` and `AF_NETLINK` sockets.

## Local API

One JSON request per line on the socket, one JSON response per line: `{"ok":true,"result":...}` or `{"ok":false,"error":"..."}`.

| Request | Result |
| --- | --- |
| `{"op":"status"}` | `{"on":true,"enforcing":true,"apps":2,"cgroups":14,"pending":42}`; `pending` only while a remote change waits |
| `{"op":"switch","on":false}` | `{"pending":60}` for a remote caller, `{}` otherwise; turns the firewall on or off |
| `{"op":"rules"}` | The rule document |
| `{"op":"replace","rules":{...}}` | `{"pending":60}` for a remote caller, `{}` otherwise |
| `{"op":"put","rule":{...}}` | The same; adds or replaces one app's rule |
| `{"op":"remove","app":"..."}` | The same; the app is allowed again |
| `{"op":"confirm"}` | `{}` |
| `{"op":"activity"}` | A list of `{"app","destination","domain","reason","count","first","last"}`, times in Unix seconds, reasons `app` or `sites` |

## Known Limits

- Names hidden by encrypted DNS (a browser's own DNS over HTTPS, or DNS over TLS in systemd-resolved) cannot be matched, so such an app reaches only its CIDRs. The attempts show in Activity.
- A cgroup is matched once, by the first process the helper sees in it, so an executable rule applies to programs in a unit of their own (`ztnet firewall run`), not to one program inside a terminal's unit.
- Addresses learned from DNS go to every app that lists the name, because answers reach systemd-resolved before the app.
- The LAN is always open to the firewall. Whether LAN traffic goes through the exit node stays tailscaled's Local Network Access setting.
- The rules are for programs that do not try to get around them. A program that runs as the member can start itself in another unit or from another path, or, when limited, ask a DNS server of its own choice.
- A script has no executable of its own: its connections belong to its interpreter. Start it with `ztnet firewall run` under a name with a rule.

## Checks

| Check | Covers |
| --- | --- |
| `cargo test -p ztnet-firewall` | Rule validation, the shared vectors, ruleset generation, packet and DNS parsing, netlink messages, `/proc` tables, unit names, Activity |
| `sudo scripts/test-firewall.sh <ztnet-firewalld>` | The helper, with the capabilities its unit gives it, in a network namespace with stand-in apps in their own cgroups, a stand-in for a rootless container, a stand-in LAN, tailnet peer, internet and DNS server: every behavior listed at the top of the script. CI runs it on `ubuntu-latest` |
| `scripts/test-linux-package.sh <agent.deb> <ztnet-firewalld> [image]` | The package installs the helper, its unit and the group, `ztnet firewall` reaches it, and purge removes it |

Not yet checked by a run: Skip Exit Node against a real exit node, real desktop apps started by GNOME or KDE, and a reboot of a real machine. They belong to the end-to-end acceptance in #10.
