# The Idea of ZTNET

## The Idea

ZTNET is a simple, straightforward private network for a home lab, for the lab's administrator and the people they invite. It works with the owner's current hosted Tailscale setup and with a possible self-hosted Headscale setup. Its value is a simpler member experience and useful home-lab controls without weakening the security properties the lab relies on. It is a network app with optional agents for Headquarter, Proton and a firewall. The Zero Trust network's security comes ahead of custom features. The full text of the first requirements is in [requirements](product/requirements.md), and [traceability](product/traceability.md) says what covers each one.

## Who Uses It

| Role | May |
| --- | --- |
| Member | Join with a server address and an administrator's token, turn the network on and off, and see their own status and basic connectivity. Never a full network topology or other people's devices |
| Restricted member | Reach only what the access policy allows ([roles](access.md)) |
| Administrator | Issue invites, approve devices, and control who reaches what and who may offer or use an exit node. Administration stays separate from the member screens |
| AI client of the administrator | Read the network's settings, never change them |

## What It Does

The list is in the order of use.

1. A member must be able to join hosted Tailscale or Headscale with a server address and token, see a pending approval, their own IP and online status, and connect and disconnect.
2. ZTNET must keep private devices reachable across networks, with access controls, exit nodes, configurable DNS and local network access.
3. On a configured trusted home network the phone or desktop must pause a redundant tunnel and resume it on leaving, and a deliberate disconnect must stay a disconnect.
4. A person must choose what changes at home and away for each agent. The firewall and the Headquarter agent stay on in both places ([#134](https://github.com/host39/ztnet/issues/134)).
5. A person must be able to back up and restore the configuration on the device.
6. An administrator's AI client must be able to inspect the network read only, through MCP.
7. A small OpenWrt router must join, make local routes and services reachable and keep routine routing fast.
8. The exit node picker must have one Proton entry, greyed out until Proton's command line or Proton Pack is there ([#136](https://github.com/host39/ztnet/issues/136), [#137](https://github.com/host39/ztnet/issues/137), [#138](https://github.com/host39/ztnet/issues/138)).
9. Settings must have hints for Headquarter and the firewall, and one setting must hide all hints, the Proton one included ([#131](https://github.com/host39/ztnet/issues/131)).
10. A person who wants the report to Headquarter must get it with ZTNET, on a computer or router in one setup step, and on a phone in one install ([#133](https://github.com/host39/ztnet/issues/133)).
11. A person must be able to use the firewall alone, with the private network or not at all. The firewall moves to [Palladium](https://github.com/atb00ker/palladium), where ZTNET is one more place to use it ([#130](https://github.com/host39/ztnet/issues/130), [#132](https://github.com/host39/ztnet/issues/132), palladium [#101](https://github.com/atb00ker/palladium/issues/101) to [#110](https://github.com/atb00ker/palladium/issues/110)).

## Rules

- ZTNET, Palladium, Headquarter and Proton Pack each install and keep running on their own. ZTNET can use the other three, and none of the four may come to need another.
- Only a person turns on what a person turned off.
- One way out to the internet at a time: none, an exit node or Proton. Private addresses stay reachable in each case.
- ZTNET never sees the Proton password.
- Local network access is on by default, and the member can turn it off.
- No network traffic logs leave a device or router ([ADR-004](adr/004-no-traffic-logs.md)).
- Explanations go in an info box or a tooltip, and interface text is in Title Case.

## Platforms and Constraints

- Android first, then the Linux desktop with a window, macOS and Windows. Linux servers and Raspberry Pi run without a window. Small OpenWrt routers have no interface.
- Stay close to the official Tailscale clients and current with them ([ADR-001](adr/001-upstream-and-headscale-compatibility.md)).
- Keep battery use low and VPN and DNS background handling reliable. Use native code where needed.
- Keep the router part minimal, and judge flash and memory by real measurements.
- Self-hosting with Headscale must stay possible.

## Not Doing

- Tailscale SSH and file sharing, and replacing upstream behavior that is sensitive for security.
- A heavy feature bundle, or an assortment of VPN providers to make a list longer.
- Trusted network automation on stationary routers.
- A ZTNET admin web app or admin phone app, or a rewrite of the network in Rust ([ADR-001](adr/001-upstream-and-headscale-compatibility.md)).
- A per-device firewall on the router ([ADR-003](adr/003-firewall-enforcement.md)).
- IVPN, which was mentioned and not committed.

## Later

- Mullvad, out of scope for now ([ADR-007](adr/007-provider-exits.md)).
- Changes through MCP, as a separate permission decision.
- A router as an exit node, which has low priority.
- A firewall on macOS, parked and probably never ([ADR-003](adr/003-firewall-enforcement.md)).

## Assumptions

- The firewall parts of ZTNET on Linux and Android mean Palladium's firewall once it has moved, and nothing is installed by itself.
- #129 to #138 change nothing on macOS or on routers.
- In a build that cannot use an optional part, ZTNET still works and says which version can.

## Open Questions

Each proposal below is a proposal only. Nothing is decided until the owner answers on the issue.

| Question | Proposal | Where | Blocks |
| --- | --- | --- | --- |
| May Palladium's optional firewall package run a background service? | Yes, and its AppArmor part keeps having none | palladium [#101](https://github.com/atb00ker/palladium/issues/101) | The move of the firewall |
| May the firewall code change its license from PolyForm Noncommercial to MIT? Publishing it cannot be undone | Yes | palladium #101 | The move of the firewall |
| Do AppArmor and the firewall share one repository and window, with two installs? | Yes | palladium #101 | The move of the firewall |
| May the firewall log allowed connections on the device and send them nowhere? This reverses part of [ADR-004](adr/004-no-traffic-logs.md) | Yes | palladium #101 | palladium #104 and #108 |
| May a phone connect to Proton directly? This reverses part of [ADR-007](adr/007-provider-exits.md) | Yes, and the lab exit node stays | [#129](https://github.com/host39/ztnet/issues/129) | #138 |
| What happens to the firewall on Windows? | It stays in ZTNET for now, decided again after Linux and Android moved | #129 | The firewall on Windows |
| What does ZTNET need from Proton Pack? Open are whether a desktop uses the lab container or runs Proton Pack itself, how a phone connects, whether only the lab renews a connection, and how ZTNET learns that the service is on and which countries it offers | A Linux client with a local connection for ZTNET | proton-pack [#81](https://github.com/atb00ker/proton-pack/issues/81) | #137 and #138 |

## Words

| Word | Meaning |
| --- | --- |
| Tailnet | The private network of the administrator's devices |
| Control server | Hosted Tailscale or Headscale, which decides who is in the network and who reaches what |
| Exit node | A device of the network that carries another device's internet traffic |
| Trusted network | A home network that already reaches the lab, where ZTNET pauses or turns the exit node off |
| Agent | An optional part beside the network: Headquarter's report, Proton or the firewall |
| Headquarter | The [home lab management hub](https://github.com/host39/headquarter) that a device can report to |
| Proton Pack | [Proton VPN packaging](https://github.com/atb00ker/proton-pack) for places the official clients do not fit |

## What to Validate

1. An invited phone joins, reaches a private lab service away from home, saves power on the trusted home network and reconnects on leaving.
2. A restricted member cannot reach devices the policy does not allow.
3. A small router keeps doing its main job while it is in the network.
4. ZTNET works with Palladium, Headquarter and Proton all absent, and each of them works without ZTNET.
5. A person picks Proton and a country in the exit node picker, and private addresses keep answering.
