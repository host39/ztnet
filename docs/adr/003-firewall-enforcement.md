# ADR-003: Per-App Firewall Enforcement on Linux and Android

## Status

Accepted (#31). The owner answered the open questions on 2026-12-19; the remaining defaults below may still be changed by the owner. Linux is built in #32 ([docs/firewall.md](https://github.com/atb00ker/palladium/blob/main/docs/firewall.md)), Android in #33 ([docs/firewall-android.md](../firewall-android.md)).

[ADR-011](011-core-and-optional-agents.md) assigns Linux and Android firewall ownership to Palladium. This record describes the ZTNET implementation during the migration.

## Context

The requirements ask for a firewall that works with the private network, without it, or not at all: per app, block Wi-Fi or mobile data, limit an app to chosen destinations, see its connection attempts, and let an app skip the exit node. A member picks rules in ZTNET and never touches UFW, nftables, iptables or system firewall settings. Android comes first, desktop only where the platform honors the behavior.

The owner settled the open questions on 2026-12-19:

- **Per app only.** Each app has one of three modes: Allow Everything, Block Everything, or Only These Sites. There is no device-wide mode.
- **Fail closed.** If the firewall helper stops or crashes, blocking stays on.
- **Linux and Android first.** Windows (#34) followed in [ADR-009](009-windows-app-and-firewall.md). macOS gets no firewall (#35), because the content filter needs a paid Apple Developer account.
- **No router firewall.** The OpenWrt component (#15) stays simple and uses fw4, the router's built-in firewall, only where its own interface needs it. ZTNET adds no per-device rules on the router.
- **nftables directly on Linux.** UFW is often missing and Fedora ships firewalld, so ZTNET writes its own nftables rules and never configures either.

## Decision

### Shared Rule Model

One JSON document per device, the same format on both platforms. Each entry is an app rule.

| Field | Meaning |
| --- | --- |
| `app` | Android package name, or on Linux the desktop application ID (the `.desktop` file name without the suffix) or an absolute executable path |
| `mode` | `allow`, `block` or `limit` (Only These Sites) |
| `sites` | For `limit`: domain names and CIDRs. A domain matches itself and its subdomains (`example.com` matches `www.example.com`) |
| `networks` | Android only: `wifi` and `mobile`, each `true` or `false`; `false` blocks the app on that network whatever the mode |
| `skip_exit` | `true` sends the app's internet traffic outside the exit node while its mode still applies |

An app without a rule is allowed. Validation runs before anything is applied: unknown fields, a `limit` rule without sites, an invalid CIDR or domain, and a duplicate app are refused, and the previous rules stay in force. A shared file of test vectors (rule document, connection, expected verdict) is checked by both implementations, so Linux and Android agree on what a rule means.

### Always Open

Whatever the rules say, these stay reachable, so a member can never cut the device off its own management:

- Loopback, DHCP and IPv6 neighbor discovery and router advertisements.
- The tailnet (`100.64.0.0/10`, `fd7a:115c:a1e0::/48`), the subnet routes the device has accepted from peers (read from the tailscaled status), and tailscaled's own control, DERP and WireGuard traffic.
- The local resolver and DNS, so allowed sites still resolve.
- The local LAN (the directly connected subnets). Whether LAN traffic goes through the exit node stays tailscaled's Local Network Access setting.
- ZTNET itself and, on Linux, system services (only apps in user sessions are matched).

The tailnet stays open even for a blocked app. The exit node does not count as the tailnet: internet traffic through an exit node is filtered like any other internet traffic.

### Linux

- **Mechanism.** A root helper, `ztnet-firewalld`, owns one nftables table, `inet ztnet`, and replaces it as a whole with one `nft -f` transaction, so a change applies completely or not at all. It never reads, edits or flushes another table, including tailscaled's (`ip filter` and `ip nat` with the `ts-input`, `ts-forward`, `ts-postrouting` and `ts-clamp` chains in tailscaled's nftables mode, or the iptables chains of the same names). Netfilter runs every base chain on a hook and a drop in any of them is final, so ZTNET's blocks hold whether UFW, firewalld, plain iptables or nothing else is installed, and its accepts never open what another firewall drops.
- **Apps.** Desktop environments start most apps in a systemd unit of their own under the user's `app.slice` (`app-<launcher>-<app id>-<random>.scope` or `.service`); snapd and dbus-broker name their units in their own ways, and the services that dbus-daemon starts share one unit, where only the program tells them apart ([firewall.md](https://github.com/atb00ker/palladium/blob/main/docs/firewall.md)). The output chain looks up the socket's cgroup with `socket cgroupv2 level <n>` in a verdict map from cgroup to a per-app chain. A packet from a cgroup the map does not know yet goes to an NFQUEUE without the `bypass` flag. The helper reads the unit name and the executable, finds the app rule, adds the cgroup to the map and returns the verdict. Apps started from a terminal share the terminal's unit; `ztnet firewall run <app> -- <command>` starts a command in its own scope so it gets its own rule. Every packet passes the per-app chain, not only new connections, so a block also cuts connections that are already open.
- **Only These Sites.** CIDRs go into per-app nftables sets. For domains, DNS answers (UDP and TCP from port 53, including MagicDNS at `100.100.100.100`) pass through a second NFQUEUE that does have the `bypass` flag, so DNS keeps working when the helper is down. The helper parses each answer, follows CNAMEs back to the asked name, and adds the addresses of listed domains to that app's set with a timeout equal to the record TTL (at least 60 seconds). Encrypted DNS that bypasses the system resolver (a browser's own DNS over HTTPS, or DNS over TLS in systemd-resolved) hides the names, so such an app only reaches its CIDR entries; the build documents this and the attempt shows in Activity.
- **Skip Exit Node.** tailscaled sends packets that carry its bypass mark `0x80000` (mask `0xff0000`) to the main routing table instead of table 52, which holds the exit node routes. A `route` type output chain sets that mark on the app's packets to non-tailnet destinations only, so the app leaves through the normal gateway and still reaches the tailnet. Such a socket may already have picked its tailnet address as source while the exit node route was in place, so a `nat` chain masquerades marked packets that leave a non-Tailscale interface with a tailnet source address.
- **Privileges.** `ztnet-firewalld` is a systemd service running as root with its capabilities bounded to `CAP_NET_ADMIN`, and `CAP_DAC_READ_SEARCH` and `CAP_SYS_PTRACE` (to find the process of another user behind a socket, and its executable), `ProtectSystem=strict` and its own state directory. The CLI and the desktop app talk to it on `/run/ztnet/firewall.sock`. It reads the caller with `SO_PEERCRED` and accepts root and members of the `ztnet` group, which the package creates and adds the installing user to. Nothing else can change rules, and the rule file `/etc/ztnet/firewall.json` is root-owned and written only by the helper.
- **Undo on lockout.** A change from a caller without a local session (an SSH login, as logind reports it) is applied with a 60 second confirmation window. Unless `ztnet firewall confirm` arrives in time, the helper restores the previous rules. A change made at the device applies at once.
- **Fail closed.** The table is created without the `owner` flag, so it stays in the kernel when the helper exits. Known apps keep their verdicts, a new app's first packet waits in the queue and is dropped until the helper is back, and domain entries age out, so a limited app keeps losing sites rather than gaining them. systemd restarts the helper on failure.
- **Boot.** The service has `Before=network-pre.target` and `Wants=network-pre.target` and loads the saved rules before any interface comes up.
- **Uninstall.** Package removal stops the helper and deletes `table inet ztnet`; purge also deletes the rule file and the Activity data. Nothing outside ZTNET's own table is touched, so nothing else needs restoring.
- **Requirements.** The unified cgroup v2 hierarchy (the default on current Debian, Ubuntu and Fedora) and a kernel with `socket cgroupv2` matching (5.13 or later). The helper refuses to start, and says why, on anything older; there is no fallback.
- **Language.** Rust in the root Cargo workspace beside `ztnet-mcp`. It writes the ruleset as nftables text for `nft -f`, so the `ztnet` package (#27) depends on `nftables`. The helper is a compiled binary, so that package becomes architecture-specific (amd64 and arm64) instead of `all`.

### Android

- **Mechanism.** Android runs one VPN at a time, so the firewall lives in the app's own `VpnService` (the inherited `IPNService`). In firewall-only mode the service starts without signing in to a tailnet; in combined mode the same service carries both.
- **Routes.** While the firewall is on, the VPN takes the default routes for IPv4 and IPv6 and every app except ZTNET itself is inside it. The inherited per-app split tunnelling list is read as Skip Exit Node for those apps while the firewall is on, because an app outside the VPN would also be outside the firewall.
- **Filtering in Go.** A packet filter in `libtailscale` wraps the TUN device in front of tailscale's own packet path. Tailscale's own code (`tailscale.com`) is not changed. For each new flow the filter asks `ConnectivityManager.getConnectionOwnerUid` (API 29, TCP and UDP only, callable only by the active VPN) for the app, and reads Wi-Fi or mobile data from the underlying network. It then drops the flow, passes it to tailscale (tailnet destinations, and internet traffic when an exit node is in use and the app does not skip it), or hands it to a small forwarder. The forwarder terminates the flow in a user space network stack and opens it again on the underlying network with sockets passed to `VpnService.protect`, which is how internet traffic leaves in firewall-only mode and for Skip Exit Node.
- **Only These Sites.** The filter reads DNS answers on their way back to the apps and records which addresses each name returned, with the TTL (at least 60 seconds), CNAMEs followed. The VPN hands the apps the underlying network's DNS servers in firewall-only mode and Tailscale's DNS configuration in combined mode. Android resolves names in its own resolver process, so, as on Linux, an address learned for a name counts for every app that lists it. Private DNS in automatic mode would hide the names behind DNS over TLS, so while some rule lists a domain the filter refuses TCP port 853 to the VPN's DNS servers and Android falls back to plain DNS; a Private DNS hostname (strict mode) still hides them, and such apps reach only their CIDRs. (Built in #33 instead of a DNS server of ZTNET's own: reading answers needs no second resolver and keeps MagicDNS untouched.)
- **Requirements.** `getConnectionOwnerUid` needs Android 10. The firewall is offered only on Android 10 or later. The network client keeps the app's current minimum version.
- **Fail closed.** If the service stops, Android routes traffic normally unless the member has turned on Always-on VPN with Block connections without VPN in system settings. ZTNET cannot turn those on itself, so its status reports `VpnService.isAlwaysOn` and `isLockdownEnabled` and the screens in #10 ask the member to turn them on. With lockdown on, the system restarts the service and nothing leaves the device while it is down.
- **Boot.** Rules live in app storage and load when the service starts. Always-on VPN starts the service after a reboot.
- **Undo on lockout.** Rules change only on the device, and ZTNET is never filtered, so the member can always open it and undo a rule. The 60 second confirmation applies if a remote control path is added later.
- **Uninstall.** Removing the app removes its VPN profile and storage; nothing is left in the system.
- **Upstream rule.** Every touched upstream file is listed in the README under "Our Custom Changes".

### Activity

Both platforms record blocked attempts on the device only: time, app, destination address, the domain when one is known from DNS, and the reason (app blocked, network blocked, not in sites). Linux reads them from an nftables `log group`; Android records them in the filter. Repeats of the same app, destination and reason are folded into one entry with a count and last time. The list keeps at most 1000 entries and 7 days. Activity never leaves the device.

### Other Platforms

| Platform | Decision |
| --- | --- |
| Windows | [ADR-009](009-windows-app-and-firewall.md): the Windows Filtering Platform (#34) |
| macOS | No firewall (#35): the content filter needs a paid Apple Developer account |
| OpenWrt | No ZTNET firewall. #15 uses fw4 through `uci` only for its own interface and zone |

## Verified Against

| Claim | Source |
| --- | --- |
| `socket cgroupv2 level`, verdict maps keyed on it, sets with `interval` and `timeout` flags, `log group`, the queue `bypass` flag | nft(8) from nftables 1.0.9; a ruleset with a cgroup verdict map, a cgroup set and an `ip daddr` set with timeouts loaded with `nft -f` on kernel 6.18 in a scratch table. Elements are added by cgroup path, which the kernel stores as the cgroup id, so the cgroup must exist when it is added |
| Kernel 5.13 for `socket cgroupv2` | netfilter mailing list discussion of the 2021 patch; checked again on the build hosts in #32 |
| tailscaled's tables, chain names, bypass mark `0x80000` and table 52 rules | `util/linuxfw`, `tsconst` and `wgengine/router/osrouter` in tailscale.com v1.106.8, the version `apps/apk/` is synced to |
| tailscaled's nftables mode is selected with `TS_DEBUG_FIREWALL_MODE` and is not a permanent setting | Tailscale "Firewall mode in tailscaled" documentation; ZTNET works with either mode because it never touches tailscaled's rules |
| `network-pre.target` ordering for firewalls | systemd's network configuration synchronization points documentation |
| Desktop app unit names | systemd "Desktop Environments" integration document |
| `getConnectionOwnerUid` level, callers and protocols; one VPN at a time; `isAlwaysOn`, `isLockdownEnabled`; allowed and disallowed app lists cannot be mixed; `excludeRoute` from API 33 | Android `ConnectivityManager`, `VpnService` and `VpnService.Builder` reference |
| Tailscale's netstack and TUN hooks in the Android app | `libtailscale` in `apps/apk/` and `wgengine/netstack`, `net/tstun` in tailscale.com v1.106.8 |

Verified by a run in #32 (`scripts/test-firewall.sh` in CI, kernel 7.0 with cgroup v2): `socket cgroupv2` maps, both NFQUEUEs with and without `bypass`, the log group, and the table staying in force while the helper is killed. Not yet verified by a run: real desktop apps started by GNOME or KDE, Skip Exit Node against a real exit node, and anything on a phone. Each is an acceptance check in #10 or #33.

## Consequences

### Positive

- The member chooses one of three plain modes per app and never meets a firewall tool.
- A crash or a bad rule does not open what was blocked, and a member cannot lock a device out of its own tailnet, LAN or ZTNET.
- tailscaled's own rules are never touched, so upstream syncs stay simple.

### Negative

- On Linux, apps started from a terminal share the terminal's rule unless started through `ztnet firewall run`.
- Names hidden by encrypted DNS cannot be matched; such apps fall back to CIDR entries.
- On Android, all traffic passes through the app while the firewall is on, which costs battery; #33 measures it.
- On Android, staying closed while the service is down depends on the member turning on lockdown.
- Two implementations of one rule model (Rust on Linux, Go on Android), held together by the shared test vectors.
