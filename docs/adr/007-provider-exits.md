# ADR-007: ProtonVPN Exit Through a Lab Exit Node

## Status

Accepted (#14). The owner decided on 2026-12-20: ProtonVPN through a proton-pack container in the lab that is also a tailnet exit node, mostly configuration; Mullvad is out of scope for now; the client-side option is not chosen. A desktop that runs Proton's own app or CLI is an optional path, recorded but not built.

[ADR-011](011-core-and-optional-agents.md) adds one Proton choice in ZTNET. On Linux it can use the official Proton CLI or Proton Pack when available. The lab exit remains an option and remains the Android default while [#138](https://github.com/host39/ztnet/issues/138) evaluates direct phone connectivity. The deployed lab configuration is described below.

## Context

The requirements ask for an optional exit provider for internet traffic that keeps tailnet routes working, with Mullvad and ProtonVPN as the candidates, country or fastest server choice if it proves viable, and providers modeled as "virtual exits", not enrolled tailnet devices. IVPN is not committed scope. [ADR-001](001-upstream-and-headscale-compatibility.md) keeps ZTNET a thin layer over upstream Tailscale, [ADR-004](004-no-traffic-logs.md) rules out traffic logs, and [ADR-005](005-openwrt-router-component.md) leaves exit use out of the router binary.

### Findings

**One VPN at a time on phones.** Android gives the system VPN slot to one app. A member cannot run the Mullvad or Proton app beside ZTNET, so a provider has to be reached through the tailnet itself: as an exit node the ZTNET client already knows how to use.

**The client already speaks "virtual exits".** `tailscale.com` v1.106.7 has WireGuard-only peers (`tailcfg.Node.IsWireGuardOnly`, with `ExitNodeDNSResolvers`): a plain WireGuard server that the control server lists as a peer, which the client uses as an exit node without it running tailnet software. This is exactly the requirement's virtual exit. It only works when the control server lists such peers and the provider knows each device's key.

**Hosted Tailscale: Mullvad add-on.** Tailscale sells Mullvad as WireGuard-only exit nodes: the add-on is bought in the admin console (advertised at USD 5 a month for 5 devices, monthly, Standard and Premium plans), licenses go to devices first come, first served as they connect, and the access policy (`nodeAttrs` with the `mullvad` attribute) decides which devices see them. The upstream Android app already ships the Mullvad screens (country, then city, picker) that ZTNET inherits, and the client's exit node suggestion and `--exit-node=auto:any` include Mullvad nodes, picked by geographic closeness. Limits from Tailscale's documentation: still marked beta, does not work with custom DERP servers, and with Tailnet Lock each Mullvad node must be signed. The device never holds a Mullvad account.

**Headscale: no virtual exits.** Headscale has no support for WireGuard-only peers; the request (juanfont/headscale#1545, opened 2023) is still open, and the source at the time of writing has no such code. Mullvad's own integration exists only between Mullvad and Tailscale Inc.

**ProtonVPN: no Tailscale integration.** Proton has no partnership with Tailscale (a feature request on Proton's feedback forum is open). Its WireGuard setup needs Proton's unofficial authenticated API for server lists and certificates. atb00ker/proton-pack already solves that for one always-on x86-64 host ([its ADR-005](https://github.com/atb00ker/proton-pack/blob/main/docs/adr/005-protonvpn-container.md)): one `protonvpn` container holds the Proton session, runs its own WireGuard tunnel for containers that join its network namespace, and serves a LAN API that hands out peers by country or fastest server and can rotate them. Live Proton login is still unverified there.

**Mullvad without Tailscale.** A Mullvad account holds up to five WireGuard keys (devices). The relay list is public and its servers are plain WireGuard, so any Linux host can tunnel through Mullvad with a standard WireGuard configuration. Mullvad removed OpenVPN in January 2026; WireGuard is the only protocol.

**The common pattern: a provider exit node.** One always-on Linux host (in the lab) runs the provider tunnel and, in the same network namespace, upstream `tailscaled` advertising itself as an exit node (`tag:exit`, approved by the policy from #6). Every client, on hosted Tailscale or Headscale, uses it like any exit node, keeps LAN access (on by default, #6) and keeps tailnet routes, because exit routing only takes internet traffic. The cost: internet traffic goes through the lab host and its uplink, and the host is enrolled in the tailnet, which is not a virtual exit. Community reports of this setup describe roughly a 20 percent speed loss from the double tunnel.

## Options for ProtonVPN

| Option | What it takes | Size and complexity |
| --- | --- | --- |
| A. Lab exit node (chosen) | proton-pack container in tunnel mode on the lab's container network, upstream `tailscaled` in its network namespace advertising itself as an exit node (`tag:exit`) | No ZTNET code: container configuration and a test. Every client on both control servers uses it like any exit node. Internet traffic crosses the lab uplink first |
| B. Client connects to Proton directly when a "provider exit" is picked | Android: the provider WireGuard tunnel has to run inside the app's own VPN service, because Android allows one VPN app at a time, so ZTNET would patch upstream's Go engine to send `0.0.0.0/0` to a second WireGuard peer instead of an exit node. Linux: a second WireGuard interface plus policy routing that has to stay correct next to `tailscaled`'s own rules (table 52, fwmark). Each device also needs its own Proton key from proton-pack | Hundreds to low thousands of lines in upstream engine code on Android, a large patch on every sync (against ADR-001); a routing helper on Linux. Binary size grows little (WireGuard is already there), the cost is maintenance. Not chosen |
| C. Desktop with Proton's own app or CLI (optional) | Proton's official Linux CLI (`protonvpn signin`, `protonvpn connect` with `--country` or `--city`, fastest server by default) on Debian, Ubuntu and Fedora; needs NetworkManager and gnome-keyring, not headless. ZTNET would only call it, or a local proton-pack | A few lines in `ztnet` on Linux. Coexistence with `tailscaled` is unverified: Proton's kill switch can drop `tailscaled`'s control and relay traffic, and its split tunneling (beta, Fedora and Ubuntu apps) excludes apps, not addresses. Recorded, not built |

## Decision

- **ProtonVPN through a lab exit node (option A).** One proton-pack container in tunnel mode on the lab's container network, with upstream `tailscaled` joining its network namespace and advertising an exit node (`tag:exit`, approved by the policy from #6). A member picks it like any exit node; traffic goes to the lab device first and then out through ProtonVPN. LAN access stays on (#6) and tailnet traffic never uses the exit. Country choice means one exit node per country (for example `exit-proton-de`); proton-pack picks the fastest server and can rotate it. Works the same on hosted Tailscale and Headscale and on every client, routers included once they can use exits. It ships as Quadlet files for Podman and a Compose file for Docker in [`apps/exit`](../../apps/exit), with its [guide](../exit-proton.md) and test (#47).
- **The lab exit needs no provider code in ZTNET.** The optional desktop integration uses the official Proton CLI or Proton Pack through one Proton entry. See [#136](https://github.com/host39/ztnet/issues/136) and [#137](https://github.com/host39/ztnet/issues/137).
- **Mullvad is out of scope for now.** The findings above stay for later: on hosted Tailscale the add-on needs no ZTNET code and the inherited Android screens already show it; the same exit node pattern works with a Mullvad WireGuard config.
- **Direct provider exits on Android are under research.** The phone can use the lab exit today. [#138](https://github.com/host39/ztnet/issues/138) evaluates a direct route while keeping LAN and private addresses reachable.
- **Desktop with Proton's app or CLI (option C) is optional and unbuilt.** A Linux desktop that already has Proton installed may use it directly, without the exit node; ZTNET does not wrap it until coexistence with `tailscaled` (kill switch, DNS, routing) is tested. Recorded under Follow-Ups.
- **No ZTNET fork of Headscale.** If Headscale ships WireGuard-only peers (juanfont/headscale#1545), revisit: a control server that lists Proton servers as peers, with proton-pack registering each device's key, would give real virtual exits.
- **Routers: ProtonVPN on one interface through proton-pack's OpenWrt package** (see Small OpenWrt Routers below). The `ztnet` router binary still gets no exit support (ADR-005).
- **No traffic logs** (ADR-004). **IVPN stays out of scope.**

## Small OpenWrt Routers

The owner also wants ProtonVPN on the small OpenWrt routers, for a chosen interface (for example a guest Wi-Fi or one LAN), next to the `ztnet` router component. Size comes first (ADR-005: 16 MB flash, the router binary has no exit support).

### What Exists

atb00ker/proton-pack already ships an OpenWrt package: a shell script (`proton-pack`), a uci config and a procd service that keep a kernel WireGuard interface `proton` pointed at a Proton server the `protonvpn` container hands out (by country or fastest, with rotation). The router holds only its own WireGuard key and a client token, never Proton credentials. Dependencies: `kmod-wireguard`, `wireguard-tools`, plus `jsonfilter` and `uclient-fetch` from base OpenWrt. Before #49 it routed the whole router: the peer got `route_allowed_ips` for `0.0.0.0/0` in the main table, and the whole `lan` zone forwarded into the `proton` zone. It has not run on a real router yet.

### Options

| Option | Extra flash | Extra RAM | Notes |
| --- | --- | --- | --- |
| A. Native WireGuard on the router, peer from proton-pack, one interface by a netifd source rule (recommended) | About 0.1 to 0.2 MiB (`kmod-wireguard`, `wireguard-tools`, the script); no `pbr` | Under 1 MiB | The `proton` interface puts its routes in its own table (`ip4table`), a netifd `rule` sends traffic coming in on the chosen interface to that table, and a blackhole route in that table keeps it from leaking when the tunnel is down. Uses only netifd and fw4, which every image has |
| B. Same, with OpenWrt's `pbr` package for the per-interface routing | Several hundred KiB more (`pbr` and its dependencies) | A little more | More flexible (per domain, per device), not needed for one interface |
| C. Route the interface to the lab exit node over the tailnet | Brings back exit node use in `tailscaled` | More | Upstream's exit mode moves the whole router, and ADR-005 compiled it out for size. Rejected |
| D. Separate x86 box as the gateway for that network | None on the router | None | The box becomes a hard dependency for that network's internet; proton-pack's ADR-005 rejected it as the default |
| E. Router signs in to Proton itself | About 25 MB (Python) | Tens of MiB | Does not fit. Rejected |

Option A sizes are estimates from package sizes, not measured on a router.

### How It Fits with ZTNET on the Same Router

- `tailscaled` on the router runs with `--netfilter-mode=off` and adds its routes in table 52 with its own rules. The Proton rule only matches traffic coming in on the chosen interface and sits after tailscale's rules (a higher priority number), so tailnet addresses (`100.64.0.0/10`) and the router's own LANs never go into the Proton tunnel.
- fw4 gets one forwarding, from the chosen interface's zone to `proton`, instead of `lan` to `proton`. The `ztnet` zone is untouched.
- The broker is the same proton-pack container that runs the lab exit node, so one Proton session serves the exit node and every router. If the lab host is down, the router keeps its current tunnel until the certificate expires; only country changes and rotation stop.
- No traffic logs (ADR-004).

### Recommendation

Option A: change proton-pack's OpenWrt package so the tunnel serves one chosen interface (a uci `source` setting, `lan` by default) through its own routing table, a netifd rule and a blackhole fallback, replacing today's whole-router default route (no compatibility path before 1.0). Test it beside the `ztnet` package in an OpenWrt container like `scripts/test-openwrt.sh`. The Proton code stays in proton-pack; ZTNET documents the combination ([openwrt.md](../openwrt.md#one-network-through-protonvpn)). Built in #49; it also answers the network's DNS inside the tunnel and refuses its IPv6, which would otherwise leave through the uplink.

## Consequences

### Positive

- Almost no code: container configuration and a test, reusing proton-pack.
- One exit node serves every member on both control servers, with the access policy from #6 deciding who may use it.
- Proton credentials stay in one lab container, never on phones or routers.

### Negative

- Not a virtual exit: the exit is an enrolled tailnet device, and internet traffic crosses the lab uplink (community reports put the double tunnel at roughly 20 percent slower).
- When the lab host is down, the Proton exit is gone; members fall back to no exit.
- ProtonVPN depends on Proton's unofficial API through proton-pack, which can change without notice.

## Follow-Ups

- Check option C (a desktop with Proton's own app) for coexistence with `tailscaled` before building it.
- Run ProtonVPN on one router interface (#49) on a real router.
- Watch juanfont/headscale#1545.
- Verify on real devices: a phone using the Proton exit node with LAN access on.

## Sources

- Tailscale Mullvad exit nodes: <https://tailscale.com/kb/1258/mullvad-exit-nodes> and <https://tailscale.com/mullvad>
- Upstream client at `tailscale.com` v1.106.7: `tailcfg/tailcfg.go` (`IsWireGuardOnly`, `ExitNodeDNSResolvers`), `ipn/ipnlocal/local.go` (`suggestExitNodeUsingDERP`), `cmd/tailscale/cli` (`--exit-node=auto:any`); Android `ui/view/MullvadExitNodePicker.kt` under `apps/apk/`.
- Headscale WireGuard-only peers request: <https://github.com/juanfont/headscale/issues/1545>
- Proton feedback request for Tailscale exit nodes: <https://protonmail.uservoice.com/forums/932836-proton-vpn/suggestions/47601470-tailscale-exit-nodes>
- Double tunnel report: <https://dev.to/frdmp/using-tailscale-and-protonvpn-side-by-side-on-linux-i3j>
- Proton Linux CLI: <https://protonvpn.com/support/linux-cli>; Linux split tunneling (beta): <https://www.techradar.com/vpn/vpn-privacy-security/proton-vpn-expands-linux-capabilities-with-new-split-tunneling-feature>
- Mullvad device limit: <https://mullvad.net/blog/introducing-names-for-easier-device-management>; OpenVPN removal: <https://mullvad.net/blog/removing-openvpn-from-the-mullvad-vpn-app>
- atb00ker/proton-pack ADR-005 and issues #4, #6, #8.
