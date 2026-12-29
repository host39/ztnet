# The Architecture of ZTNET

This page holds engineering choices about how ZTNET is built today. A part marked Planned does not exist yet and belongs to the named open issue. What ZTNET should be is in [the idea](IDEA.md), and each choice's full record is in [the decision records](adr/README.md).

## Priorities

1. **Security of the private network.** Protocol, keys, routing and policy stay in upstream Tailscale and the control server ([idea](IDEA.md#the-idea)).
2. **Staying current with upstream.** Changes to upstream files stay small and listed, so a new release is a sync and not a port.
3. **Simple for members.** Own status and a few switches, never the whole network.
4. **Small footprint.** Low battery use on phones and little flash on routers.

## Constraints

- [Platforms and limits](IDEA.md#platforms-and-constraints) and the [rules](IDEA.md#rules).
- The [upstream Android rule](../.claude/rules/upstream-android.md) for everything under `apps/apk/`, and the [list of changes to upstream files](../README.md#our-custom-changes).
- [No traffic logs](adr/004-no-traffic-logs.md).

## Context

| Outside ZTNET | What ZTNET uses it for |
| --- | --- |
| Hosted Tailscale or Headscale | Sign-in, device approval, access policy, DNS, exit node approval |
| Official Tailscale client or `tailscaled` | The network itself on Linux, Windows and macOS. Android and routers ship a build of upstream's code |
| The home router's HTTPS server | Proof that a network is a trusted home network |
| [Headquarter](https://github.com/host39/headquarter) | Optional device agent, installed as its own process by `ztnet setup --hub` on Linux and OpenWrt. No release of the agent is pinned yet, so that step stops with a message |
| [Proton Pack](https://github.com/atb00ker/proton-pack) | The lab's Proton exit node and the OpenWrt tunnel. ZTNET's apps hold no provider code |
| [Palladium](https://github.com/atb00ker/palladium) | Nothing today. Planned: it owns the firewall on Linux, Android and Windows ([#140](https://github.com/host39/ztnet/issues/140), [#130](https://github.com/host39/ztnet/issues/130), [#132](https://github.com/host39/ztnet/issues/132)) |
| AI client | Reads the network through `ztnet-mcp` |

## Domain Model

There is no domain package. The records are small, and shared test vectors under `spec/` hold the implementations of one rule together.

| Record | Rules | Guides |
| --- | --- | --- |
| Firewall rule document | One rule per app: `allow`, `block` or `limit` with sites, network blocks (Android) and `skip_exit`. Checked as a whole before anything changes | [Linux](https://github.com/atb00ker/palladium/blob/main/docs/firewall.md#rules), [Android](firewall-android.md#rules), [vectors](../spec/firewall/vectors.json) |
| Activity | Blocked attempts and connection changes, capped, kept on the device | [ADR-003](adr/003-firewall-enforcement.md) |
| Trusted networks | Name, optional Wi-Fi name, router key pin, Pause At Home, what happens at home, and the remembered `paused` network | [Guide](trusted-networks.md), [vectors](../spec/trusted/vectors.json) |
| Backup | All of the configuration, restored whole or not at all, without keys or tokens | [Guide](backup.md), [vectors](../spec/backup/vectors.json) |
| Access policy | Roles and tags, owned by the control server | [Guide](access.md), [`spec/policy/`](../spec/policy/policy.hujson) |

## Apps and Packages

| Part | What it is | Built from and depends on |
| --- | --- | --- |
| `apps/apk/` | Upstream's Android app with ZTNET's member screens (Kotlin) and the firewall, trusted network and backup logic (Go) | Vendored upstream tree, `tailscale.com` |
| `apps/device/` | One Rust program. On Linux `ztnet-firewalld`, the firewall service that also answers the desktop app and backup. On Windows the `ZTNET` service and command, with the firewall. On macOS the `ztnet` command, without one | `packages/windows` on Windows |
| `apps/dca/` | The desktop window and tray menu (Tauri, React) | Local sockets and pipes of `apps/device`, `packages/windows` on Windows |
| `apps/linux/` | The `ztnet` package: the setup and trusted network command (shell), service units and the Headquarter pin | `apps/device`, the `tailscale` and `nftables` packages |
| `apps/exe/` | Windows installer settings | `apps/dca`, `apps/device` |
| `apps/dmg/` | macOS disk image settings | `apps/dca`, `apps/device` |
| `apps/openwrt/` | The router package: slimmed upstream `tailscaled`, the `ztnet` command, procd and UCI | `tailscale.com` at the version in `apps/apk/go.mod` |
| `apps/exit/` | Quadlet and Compose files for a Proton exit node in the lab | A Proton Pack image and upstream's Tailscale image |
| `apps/mcp/` | `ztnet-mcp`, the read-only MCP server | The control server's API only |
| `packages/windows/` | The calls into Windows, and the only unsafe Rust | The `windows` crates |
| `spec/` | Test vectors and the reference policy that several implementations share | Nothing |

`apps/mcp`, `apps/device` and `packages/windows` form the root Cargo workspace. The desktop shell is a workspace of its own because it needs WebKitGTK. `apps/dca` is the short name for desktop computer application.

Planned changes to this map:

- The Linux build of `apps/device` loses nftables, the rules and Activity and gets a name for what is left. The `ztnet` package loses the `nftables` dependency. The Windows firewall stays until [#140](https://github.com/host39/ztnet/issues/140) removes it ([#130](https://github.com/host39/ztnet/issues/130), after palladium [#102](https://github.com/atb00ker/palladium/issues/102)).
- The desktop window replaces its Firewall page on Linux with pages for Headquarter and the firewall that use Palladium's service when it is there, one Proton entry and Hide Hints ([#131](https://github.com/host39/ztnet/issues/131)).
- On Windows the service and the window lose the firewall. ZTNET keeps the network service, removes its own filters on update or uninstall and shows Palladium's rules when it is installed ([#140](https://github.com/host39/ztnet/issues/140), after palladium [#113](https://github.com/atb00ker/palladium/issues/113)). macOS keeps having no firewall.
- Android is built in three variants with one app identity: ZTNET, ZTNET with Headquarter and ZTNET Full. Only Full holds a firewall, taken from a pinned commit of Palladium ([#132](https://github.com/host39/ztnet/issues/132)). The two larger ones include Headquarter's agent as a library ([#133](https://github.com/host39/ztnet/issues/133)).
- Proton appears as one exit choice, through code in ZTNET that controls Proton's command line ([#136](https://github.com/host39/ztnet/issues/136)) or through Proton Pack on Linux ([#137](https://github.com/host39/ztnet/issues/137)), and on Android in ZTNET Full ([#138](https://github.com/host39/ztnet/issues/138)). Research there picks the phone's route first. The default until then is the Proton Pack container at home as the exit node, and a direct WireGuard tunnel inside the app, without patching Tailscale's engine, is allowed.

## Data

| Platform | ZTNET keeps | Network keys |
| --- | --- | --- |
| Android | Rules, trusted networks and Activity in app storage, rules outside Android's backups | Upstream's app storage |
| Linux | `/etc/ztnet/firewall.json`, state and Activity in `/var/lib/ztnet` | `tailscaled` |
| Windows | `C:\ProgramData\ZTNET`, for administrators | The Tailscale app |
| macOS | `~/Library/Application Support/ZTNET` | The Tailscale app |
| OpenWrt | `/etc/config/ztnet` | `/etc/ztnet/`, kept by sysupgrade |

ZTNET has no server, database or sync of its own. Devices, users and policy live in the control server. [Backup and restore](backup.md) covers phones and computers, and routers use OpenWrt's backup. A Headquarter agent keeps its own key in its own process.

## Interfaces

- **Sign-in** is upstream's: a server address with an auth key or the browser ([ADR-001](adr/001-upstream-and-headscale-compatibility.md)).
- **Desktop.** One JSON request and response per line. Linux has `/run/palladium/firewall.sock` for the [firewall](https://github.com/atb00ker/palladium/blob/main/docs/firewall.md#local-api) and `/run/ztnet-desktop.sock` for the [network](desktop.md#how-it-works), both for root and the `ztnet` group. Windows uses named pipes ([guide](windows.md#how-it-works)). On macOS the window runs `ztnet` itself ([guide](macos.md#how-it-works)).
- **`tailscaled`** is reached through its local API and command line.
- **Android** takes upstream's intents from other apps ([list](android.md#what-other-apps-can-switch)) and has a control path for adb ([guide](firewall-android.md#control-path)).
- **MCP** is stdio, with `GET` requests to the control server only ([guide](mcp.md)).

## Shared Concerns

- **Security.** Sign-in and policy belong to the control server. ZTNET enforces caller checks on its local sockets and pipes. Unsafe Rust is allowed only in `packages/windows`. The [security review skill](../.claude/skills/ztnet-security-review/SKILL.md) lists what to check.
- **Privacy.** See [ADR-004](adr/004-no-traffic-logs.md). A backup names apps, sites and Wi-Fi networks and holds no secrets.
- **Logs and errors.** Rust logs with `tracing` and dotted keys ([rule](../.claude/rules/rust-imports.md)).
- **Tests.** Unit tests, shared vectors, and package, network and emulator tests in CI ([checks](dev.md#checks)). Windows and macOS jobs are switched off until shortly before a release ([CI](dev.md#ci)).
- **Languages and accessibility.** ZTNET's own screens are in English. No accessibility review is recorded.

## Deployment

Releases are meant to be GitHub Actions builds attached to GitHub releases. The repository has CI, security and upstream sync workflows and no release workflow, and its own version is still `0.0.0`. The Android app follows upstream's version. Install guides: [Linux](linux.md), [desktop](desktop.md), [Windows](windows.md), [macOS](macos.md), [OpenWrt](openwrt.md), [exit node](exit-proton.md). A daily workflow [syncs upstream](dev.md#upstream-sync).

## Decisions

The records hold the reasons and rejected options. The date is the one the record states. Versions and support status were not checked again for this page.

| # | Choice | Reason | Rejected | Date |
| --- | --- | --- | --- | --- |
| [001](adr/001-upstream-and-headscale-compatibility.md) | Thin layer over upstream, no ZTNET admin UI | Upstream's security fixes | Rust rewrite, submodule, subtree merges | Versions as of 2026-12-17 |
| [002](adr/002-read-only-admin-mcp.md) | Own read-only MCP server | No write access by construction | Community servers, full access API keys | Versions as of 2026-12-17 |
| [003](adr/003-firewall-enforcement.md) | Per-app firewall with nftables on Linux and in the VPN service on Android | One VPN slot on Android, fail closed | UFW or firewalld, a router firewall | 2026-12-19 |
| [004](adr/004-no-traffic-logs.md) | No traffic logs | Member privacy | Router connection logs | 2026-12-20 |
| [005](adr/005-openwrt-router-component.md) | Upstream `tailscaled` with fewer features | 16 MB flash routers | The full build, 8 MB support | 2026-12-20 |
| [006](adr/006-connectivity-access-dns-exit.md) | Access, DNS and exits from the control server | Already provided | ZTNET controls of its own | Not dated |
| [007](adr/007-provider-exits.md) | Proton through a lab exit node | No provider code in ZTNET | Client-side provider tunnels | 2026-12-20 |
| [008](adr/008-pause-on-trusted-networks.md) | One pause decision, router key check. The record is still marked proposed | A Wi-Fi name can be copied | Connect Anyway button | 2026-12-23 |
| [009](adr/009-windows-app-and-firewall.md) | Windows Filtering Platform from user space | No driver signing needed | Callout driver, Windows Firewall rules, own DNS proxy | Not dated |
| [010](adr/010-macos-app.md) | macOS without firewall, service or root | No developer account | Launch daemon, pf | 2026-12-23 |

| [011](adr/011-core-and-optional-agents.md) | Independent core and optional agents | Each component works alone | Bundled firewall in the core | 2026-12-29 |

## Risks

- Proton's command line beside Tailscale is untested, and so is Proton Pack with a real account ([#135](https://github.com/host39/ztnet/issues/135)).
- Real phones, desktop apps under GNOME or KDE and real routers are not all verified; each guide names its limits.
- An upstream release can conflict with ZTNET's hooks and wait for a person ([#95](https://github.com/host39/ztnet/issues/95)).
- The move of the firewall spans two repositories, so their order of work matters.
- Headscale administration through MCP waits for a stable Headscale 0.30.
