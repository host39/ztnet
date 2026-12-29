# Requirements Traceability

Maps each requirement in [requirements.md](requirements.md) to the issue that delivers it, behavior already in the repository, or a deliberate defer or out-of-scope decision. [requirements.md](requirements.md) is copied unchanged from issue #2; decisions made since then are noted here, not edited into it. The product idea, which started from the same issue, is [IDEA.md](../IDEA.md).

## Decisions That Narrow the Requirements

- [ADR-001](../adr/001-upstream-and-headscale-compatibility.md) settles the upstream question: ZTNET is a thin layer over the official Tailscale clients, synced linearly by `scripts/sync-upstream.sh`. A Rust server is not built, because the research did not justify one.
- host39/headquarter ADR-006 settles the shared device component (#3), confirmed by the owner on 2026-12-19: installing ZTNET also makes the Headquarter connection when the person turns it on. ZTNET installs the released Headquarter agent beside its network component, two processes with separate keys, one setup step, only where the footprint fits. The bundled agent collects system logs (the systemd journal on Linux, `logread` on OpenWrt) as well as application logs.
- [ADR-003](../adr/003-firewall-enforcement.md) settles the firewall (#31), with the owner's answers of 2026-12-19: per-app modes only (Allow Everything, Block Everything, Only These Sites), no device-wide mode; blocking stays on when the firewall helper crashes; Linux and Android only, Windows parked for later and macOS parked, probably never (no paid Apple Developer account); the router stays simple and uses its built-in firewall (fw4) where needed, with no per-device router firewall; on Linux ZTNET writes nftables rules directly instead of UFW or firewalld.
- [ADR-004](../adr/004-no-traffic-logs.md) records the owner's decision of 2026-12-20: neither ZTNET nor Headquarter collects network traffic logs anywhere (no per-connection, flow or traffic logs from routers or devices). The validation scenario about telling private from exit traffic is dropped (#22 closed as not planned).
- [ADR-005](../adr/005-openwrt-router-component.md) settles the router component (#15), with the owner's answers of 2026-12-20: size comes first, 16 MB flash routers are the target and 8 MB routers are not supported for now; tailnet names may reach the LAN up to 15 minutes late rather than carry upstream's 3 MiB resolver, with Headquarter able to trigger a refresh (#28). Log upload and network flow logs are compiled out of the router binary.
- [ADR-006](../adr/006-connectivity-access-dns-exit.md) settles #6: upstream clients and the control server already provide connectivity, access controls, exit permissions and DNS, so ZTNET adds a reference policy with its own tests (`spec/policy/policy.hujson`), a real-device test of it, and LAN access on by default while an exit node is in use. SSH and file sharing stay off.
- [ADR-007](../adr/007-provider-exits.md) settles the provider exits (#14), with the owner's decision of 2026-12-20: ProtonVPN through a proton-pack container in the lab that is also a tailnet exit node, mostly configuration; Mullvad out of scope for now; client-side provider exits not chosen; a desktop with Proton's own app or CLI recorded as optional.
- [ADR-010](../adr/010-macos-app.md) records the owner's decision of 2026-12-23: ZTNET runs on macOS without a firewall and without a developer account.
- [ADR-011](../adr/011-core-and-optional-agents.md) assigns the Linux and Android firewall to Palladium and records the optional integrations. [#140](https://github.com/host39/ztnet/issues/140) tracks the owner-deferred Windows handoff.
- ADR-001 also settles administration: ZTNET builds no admin UI and no admin phone client. Administrators use hosted Tailscale's console or Headscale's own tools (#8), and Copilot uses MCP (#7).

## Member and Administrator Journeys

| Requirement | Covered by |
| --- | --- |
| Join with server address and administrator-issued token | #9: the Join screen on Android ([android.md](../android.md)), with an invite token or the browser; #12: the same on the Linux desktop ([desktop.md](../desktop.md)) |
| Pending approval, own IP, online status, connect/disconnect | #9 on Android ([android.md](../android.md)); #12 on the Linux desktop ([desktop.md](../desktop.md)); design in #17 |
| Ordinary users never see the rest of the topology or other devices | #9, #12 acceptance criteria; #8 for the admin side |
| Hosted Tailscale and Headscale both supported | ADR-001 (Headscale from 0.29 stable); verified per client in #9 and #12 |
| Administrator issues invites, approves devices, controls access and exit permissions | #8 (Headscale web UI evaluation), hosted Tailscale console; no ZTNET admin UI (ADR-001) |
| Device-to-device reachability, access controls, exit use/advertise permissions | #6: upstream and the control server ([ADR-006](../adr/006-connectivity-access-dns-exit.md)); reference policy and roles in [access.md](../access.md), checked by `scripts/test-policy.sh` |
| Configurable DNS, local-LAN reachability on by default | #6: DNS on the server ([access.md](../access.md)); LAN access through an exit on by default on Android and Linux. Client DNS controls also assessed in #10 |
| Copilot reads admin state through MCP | `ztnet-mcp` (#7, [ADR-002](../adr/002-read-only-admin-mcp.md), [docs/mcp.md](../mcp.md)): hosted Tailscale now; Headscale once 0.30 is stable |
| Copilot writes through MCP | Deferred: a separate permission decision after #7 |
| Pause on a trusted home network, resume on leaving, keep a manual disconnect | #13 ([ADR-008](../adr/008-pause-on-trusted-networks.md), [trusted-networks.md](../trusted-networks.md)): Android and Linux; or only the exit node off at home (owner, 2026-12-20). On/off is the member's alone and Pause At Home is a switch of its own (owner, 2026-12-23) |
| Reliable, battery-efficient VPN and DNS background handling | #13 (wake-ups only while paused; battery and real transitions checked on devices with the owner); #9 and #12 for the clients |
| Back up and restore the whole configuration on the device, without an account or a server | #52 ([backup.md](../backup.md)): Android and Linux; in Settings on Android and in the Linux desktop app, and with commands on Linux. Routers use OpenWrt's own backup ([openwrt.md](../openwrt.md)) |
| Trusted network automation on routers | Out of scope (requirements exclude stationary routers) |
| Tailscale SSH and file sharing | Out of scope for the minimal client (#6): no `ssh` rules in the reference policy, file sharing turned off on the server ([access.md](../access.md)) |

## Optional Controls

| Requirement | Covered by |
| --- | --- |
| Firewall-only, network-only and combined modes | #10 (screens), [ADR-003](../adr/003-firewall-enforcement.md) (#31), #32 (Linux), #33 (Android) |
| Per-app Wi-Fi/mobile blocks, IP/domain allowlists, visible attempts, per-app exit bypass (Android first) | #10 (screens, [android.md](../android.md)), #33 (Android enforcement, [firewall-android.md](../firewall-android.md)), #32 (Linux, without Wi-Fi/mobile) |
| Explicit firewall bypass toggle | Dropped: Allow Everything, Skip Exit Node and Network Only cover it (#10) |
| Firewall on desktop | #10, #12 ([desktop.md](../desktop.md)) and #32 on Linux, #34 on Windows ([windows.md](../windows.md), ADR-009). None on macOS (#35, ADR-003) |
| Firewall enforced by ZTNET with no manual UFW, nftables, iptables, pf or Windows Firewall setup; no lockout; rules kept across reboot | ADR-003 (#31), then #32, #33 and #34 |
| Firewall on the router | Out of scope (ADR-003): no per-device router firewall; #15 uses fw4 only for its own interface |
| Mullvad and ProtonVPN as virtual exits that keep tailnet routes | ADR-007: ProtonVPN through a lab exit node (an enrolled device, not a virtual exit), recipe in [exit-proton.md](../exit-proton.md) (#47), checked by `scripts/test-exit-proton.sh`; Mullvad out of scope for now; virtual exits on Headscale wait for juanfont/headscale#1545 |
| Fastest server or country selection | ADR-007: proton-pack picks the fastest server and can rotate it; one exit node per country ([exit-proton.md](../exit-proton.md)) |
| IVPN | Out of scope (mentioned, not committed) |

## Router Experience and Scope

| Requirement | Covered by |
| --- | --- |
| Small OpenWrt router joins, advertises local routes, reaches private services | #15: `ztnet` OpenWrt package ([docs/openwrt.md](../openwrt.md)), tested end to end in an OpenWrt container with Headscale |
| Measure real flash and RAM budgets | #15: measured from the builds and in a container (ADR-005); real router hardware still open |
| Chosen interface uses an outbound exit without diverting private traffic | Not built (ADR-005): upstream's exit mode moves the whole router; OpenWrt's WireGuard and `pbr` cover one interface; for ProtonVPN, proton-pack's OpenWrt package on one interface through a netifd rule (ADR-007) |
| Router as an exit itself | Deferred (ADR-005): left out of the router binary |
| Shared device component with Headquarter | #3 (decided, host39/headquarter ADR-006); bundle on Linux #27 ([docs/linux.md](../linux.md)), on OpenWrt #28 ([docs/openwrt.md](../openwrt.md)); network status in Headquarter host39/headquarter#105 |
| System logs, not only application logs, from the bundled Headquarter agent | #27, #28 |
| Align remaining identifiers with ZTNET | #4: application ID and app name done; README "Our Custom Changes" lists what stays upstream. Icons: #9 |
| Verify whether Headscale has an admin UI before building one | #8 |

## What to Validate

| Scenario | Covered by |
| --- | --- |
| Invited phone reaches a private lab service away from home | #9, #6 |
| Saves power on the trusted home network and reconnects on leaving | #13 |
| Restricted member cannot reach unauthorized devices | #6: `scripts/test-policy.sh` in CI, on Headscale with real devices |
| Small router keeps its main workload | #15 acceptance criteria |
| Administrator tells private traffic from internet exit traffic | Dropped by decision ([ADR-004](../adr/004-no-traffic-logs.md)): no traffic logs are collected; #22 closed as not planned |

## Supporting Work

| Need | Issue |
| --- | --- |
| Repository aligned with the shared template | #1 |
| Root CI and automated upstream sync pull requests | #20 |
| Member UI design and guide | #17 (design assets cleanup in #18) |
