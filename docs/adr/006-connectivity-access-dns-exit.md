# ADR-006: Connectivity, Access, DNS and Exit Controls From Upstream

## Status

Accepted (recommended default from #6; the owner may still change it)

## Context

Issue #6 asks for device-to-device connectivity, access controls, configurable DNS, permission to use or advertise an exit node, and local-LAN reachability on by default, with Tailscale SSH and file sharing left out of the minimal client. Its acceptance criterion: authorized devices reach permitted resources and denied paths stay closed. [ADR-001](001-upstream-and-headscale-compatibility.md) makes ZTNET a thin layer over the official Tailscale clients, so the first question is how much of this upstream already does.

### What Upstream Already Provides

| Need | Upstream feature | Hosted Tailscale | Headscale 0.29 |
| --- | --- | --- | --- |
| Device-to-device connectivity | WireGuard mesh with NAT traversal and relays | Yes | Yes |
| Access controls | Policy file (`acls`, `groups`, `tagOwners`, `autogroup:self`), enforced on every receiving device | Admin console, Access controls | `policy.path` or `headscale policy set` |
| Policy tests | `tests` block, run when the policy is saved | Yes | Yes (`headscale policy check`); people resolve through their devices |
| Permission to use an exit node | `autogroup:internet` as a destination | Yes | Yes |
| Permission to advertise an exit node | Approval of the offer, `autoApprovers.exitNode` | Yes | Yes |
| Configurable DNS | Server DNS settings (MagicDNS, nameservers, split DNS); client switch "Use Tailscale DNS" (Android) and `--accept-dns` (Linux) | Admin console, DNS | `dns:` in the server config |
| LAN while using an exit node | `ExitNodeAllowLANAccess` (Android switch, Linux `--exit-node-allow-lan-access`) | Client side | Client side |
| SSH and file sharing | Tailscale SSH needs `ssh` rules; file sharing is a tailnet setting | Off without rules; Taildrop in the console | Off without rules; `taildrop.enabled` |

Only one item does not match the requirements as shipped: upstream turns LAN access off by default while an exit node is in use. Everything else is configuration on the server ZTNET already relies on.

Two upstream behaviors shape the rest. An exit node never forwards to its own connected networks (upstream treats an exit like guest Wi-Fi), and `autogroup:internet` excludes private address ranges, so an exit carries internet traffic only. And Headscale's policy tests resolve a person through their devices, so a test for someone with no device yet fails until they join; Headscale still starts and logs the failure.

## Decision

- **No new connectivity, access or DNS code.** ZTNET ships a reference policy, [`spec/policy/policy.hujson`](../../spec/policy/policy.hujson), valid on both servers, with three roles: admins reach everything and may use any exit; members reach their own devices and the tagged lab services and may use exit nodes; restricted members reach one lab service port and nothing else. Lab services and exits are tagged devices that only admins set up. Only a device tagged `tag:exit` may offer an exit, and its offer is approved on joining. The policy carries its own `tests` block, so a later edit that opens a denied path is refused by the server.
- **The acceptance criterion is a test, not a claim.** `scripts/test-policy.sh` runs the reference policy on a local Headscale 0.29.8 with real upstream `tailscaled` devices in network namespaces and checks every allowed and denied path, exit permissions and LAN access through an exit. CI runs it on every pull request.
- **LAN access on by default.** The Android app sets `ExitNodeAllowLANAccess` at each sign-in and when an automation intent selects an exit without saying otherwise; `ztnet setup` on Linux sets it after joining. A person can still turn it off; on Android a later sign-in turns it back on. Routers are unaffected: the router binary has no exit node support (ADR-005).
- **DNS stays the server's.** Administrators set MagicDNS, nameservers and split DNS on hosted Tailscale or in Headscale's `dns:` config; clients keep upstream's default of accepting it, and the upstream switch to turn it off. Client DNS controls beyond that stay with #10.
- **SSH and file sharing stay off.** The reference policy has no `ssh` section. Administrators turn file sharing off in the hosted Tailscale console or with `taildrop.enabled: false` on Headscale. ZTNET adds no screens for either.

## Consequences

### Positive

- The whole of #6 is three small upstream patches, one setup line, a policy file and a test, with no code to keep in step with upstream's routing and policy engine.
- The same policy file works on hosted Tailscale and Headscale, and the server refuses edits that break its tests.

### Negative

- Access control is only as good as the policy an administrator writes; the reference covers the roles above, and other layouts need their own rules and tests.
- On Headscale, the policy's tests fail until every named person has a device.
- On Android, a person who turned LAN access off finds it on again after signing in again.
- Hosted Tailscale's evaluation of the policy and its tests is not checked by CI (tailscale.com is not reachable from the test environment).

## Follow-Ups

- #8: the Headscale web UI evaluation should show these roles and exit approvals.
- #9 and #12: member screens for exit nodes, LAN access and DNS follow the design in #17.
- Verify the reference policy in a hosted Tailscale tailnet, including its `tests` block.
