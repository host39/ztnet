# ADR-007: Optional Mullvad and ProtonVPN Exits

## Status

Proposed (research in #14). The defaults below are the recommendation; the owner may still change them. Nothing is built by this decision.

## Context

The requirements ask for an optional exit provider for internet traffic that keeps tailnet routes working, with Mullvad and ProtonVPN as the candidates, country or fastest server choice if it proves viable, and providers modeled as "virtual exits", not enrolled tailnet devices. IVPN is not committed scope. [ADR-001](001-upstream-and-headscale-compatibility.md) keeps ZTNET a thin layer over upstream Tailscale, [ADR-004](004-no-traffic-logs.md) rules out traffic logs, and [ADR-005](005-openwrt-router-component.md) leaves exit use out of the router binary.

### Findings

**One VPN at a time on phones.** Android (and iOS) give the system VPN slot to one app. A member cannot run the Mullvad or Proton app beside ZTNET, so a provider has to be reached through the tailnet itself: as an exit node the ZTNET client already knows how to use.

**The client already speaks "virtual exits".** `tailscale.com` v1.106.7 has WireGuard-only peers (`tailcfg.Node.IsWireGuardOnly`, with `ExitNodeDNSResolvers`): a plain WireGuard server that the control server lists as a peer, which the client uses as an exit node without it running tailnet software. This is exactly the requirement's virtual exit. It only works when the control server lists such peers and the provider knows each device's key.

**Hosted Tailscale: Mullvad add-on.** Tailscale sells Mullvad as WireGuard-only exit nodes: the add-on is bought in the admin console (advertised at USD 5 a month for 5 devices, monthly, Standard and Premium plans), licenses go to devices first come, first served as they connect, and the access policy (`nodeAttrs` with the `mullvad` attribute) decides which devices see them. The upstream Android app already ships the Mullvad screens (country, then city, picker) that ZTNET inherits, and the client's exit node suggestion and `--exit-node=auto:any` include Mullvad nodes, picked by geographic closeness. Limits from Tailscale's documentation: still marked beta, does not work with custom DERP servers, and with Tailnet Lock each Mullvad node must be signed. The device never holds a Mullvad account.

**Headscale: no virtual exits.** Headscale has no support for WireGuard-only peers; the request (juanfont/headscale#1545, opened 2023) is still open, and the source at the time of writing has no such code. Mullvad's own integration exists only between Mullvad and Tailscale Inc.

**ProtonVPN: no Tailscale integration.** Proton has no partnership with Tailscale (a feature request on Proton's feedback forum is open). Its WireGuard setup needs Proton's unofficial authenticated API for server lists and certificates. atb00ker/proton-pack already solves that for one always-on x86-64 host ([its ADR-005](https://github.com/atb00ker/proton-pack/blob/main/docs/adr/005-protonvpn-container.md)): one `protonvpn` container holds the Proton session, runs its own WireGuard tunnel for containers that join its network namespace, and serves a LAN API that hands out peers by country or fastest server and can rotate them. Live Proton login is still unverified there.

**Mullvad without Tailscale.** A Mullvad account holds up to five WireGuard keys (devices). The relay list is public and its servers are plain WireGuard, so any Linux host can tunnel through Mullvad with a standard WireGuard configuration. Mullvad removed OpenVPN in January 2026; WireGuard is the only protocol.

**The common pattern: a provider exit node.** One always-on Linux host (in the lab) runs the provider tunnel and, in the same network namespace, upstream `tailscaled` advertising itself as an exit node (`tag:exit`, approved by the policy from #6). Every client, on hosted Tailscale or Headscale, uses it like any exit node, keeps LAN access (on by default, #6) and keeps tailnet routes, because exit routing only takes internet traffic. The cost: internet traffic goes through the lab host and its uplink, and the host is enrolled in the tailnet, which is not a virtual exit. Community reports of this setup describe roughly a 20 percent speed loss from the double tunnel.

## Decision

- **Providers stay optional, and ZTNET builds nothing for them now.** No provider code in the clients, the router package or the Linux package.
- **Hosted Tailscale with Mullvad: use Tailscale's add-on as it is.** The owner buys the add-on and grants it in the access policy. ZTNET keeps upstream's Mullvad screens and exit node suggestion unchanged; this is the only true virtual exit available today, with country, city and closest-server choice from upstream.
- **Every other case: a provider exit node.** ProtonVPN on either server, and Mullvad on Headscale, use one Linux host running the provider tunnel plus upstream `tailscaled` as a tagged exit node. For ProtonVPN that host is the proton-pack container in tunnel mode, with `tailscaled` joining its network namespace; for Mullvad a plain WireGuard configuration. Country choice means one exit node per country (for example `exit-proton-de`); fastest server and rotation come from proton-pack. Documenting and testing this recipe is follow-up work, not part of this decision.
- **No ZTNET fork of Headscale.** If Headscale ships WireGuard-only peers (#1545), revisit: a control server that lists provider servers as peers, with proton-pack registering each device's key, would give Headscale real virtual exits for both providers.
- **Routers stay as ADR-005 says.** A router that should send one interface through a provider uses OpenWrt's own WireGuard and `pbr`, or proton-pack's OpenWrt package for Proton; the `ztnet` router binary gets no exit support.
- **No traffic logs.** No part of this records which traffic used a provider (ADR-004). Upstream's own exit node choice stays on the device.
- **IVPN stays out of scope.**

## Consequences

### Positive

- Zero new code to keep in step with upstream; Mullvad on hosted Tailscale works with what ZTNET already inherits.
- One pattern (an exit node) covers both providers on both control servers, with the access policy from #6 deciding who may use it.
- Provider credentials stay on one lab host or with Tailscale, never on phones or routers.

### Negative

- Only hosted Tailscale with Mullvad is a virtual exit; everything else is an enrolled exit node whose internet traffic crosses the lab uplink.
- The Mullvad add-on is paid per 5 devices, beta, and needs Tailscale's own DERP servers.
- ProtonVPN depends on Proton's unofficial API through proton-pack, which can change without notice.

## Follow-Ups

- New issue: document and test the provider exit node recipe (Compose file with proton-pack or a Mullvad WireGuard config plus upstream `tailscaled`), in the style of `scripts/test-policy.sh`.
- Watch juanfont/headscale#1545; revisit virtual exits on Headscale when it ships.
- Verify on real devices: the Mullvad picker on Android against hosted Tailscale, and a provider exit node used from a phone with LAN access on.

## Sources

- Tailscale Mullvad exit nodes: <https://tailscale.com/kb/1258/mullvad-exit-nodes> and <https://tailscale.com/mullvad>
- Upstream client at `tailscale.com` v1.106.7: `tailcfg/tailcfg.go` (`IsWireGuardOnly`, `ExitNodeDNSResolvers`), `ipn/ipnlocal/local.go` (`suggestExitNodeUsingDERP`), `cmd/tailscale/cli` (`--exit-node=auto:any`); Android `ui/view/MullvadExitNodePicker.kt` under `android/`.
- Headscale WireGuard-only peers request: <https://github.com/juanfont/headscale/issues/1545>
- Proton feedback request for Tailscale exit nodes: <https://protonmail.uservoice.com/forums/932836-proton-vpn/suggestions/47601470-tailscale-exit-nodes>
- Double tunnel report: <https://dev.to/frdmp/using-tailscale-and-protonvpn-side-by-side-on-linux-i3j>
- Mullvad device limit: <https://mullvad.net/blog/introducing-names-for-easier-device-management>; OpenVPN removal: <https://mullvad.net/blog/removing-openvpn-from-the-mullvad-vpn-app>
- atb00ker/proton-pack ADR-005 and issues #4, #6, #8.
