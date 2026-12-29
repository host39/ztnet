# ADR-004: No Network Traffic Logs

## Status

Accepted (owner decision, 2026-12-20)

## Context

The requirements end with "an administrator can tell the difference between private and internet exit traffic" on a router, filed as #22. Meeting it would mean recording which connections a router or device makes and where they go, and showing that to an administrator. The owner does not want any part of ZTNET or Headquarter to record that.

## Decision

- **No traffic logs anywhere.** ZTNET collects no per-connection, flow, conntrack or traffic logs from routers, desktops or phones, and sends none to an administrator, to Headquarter, to Copilot or to anyone else. This holds for every platform and for the bundled Headquarter agent ([host39/headquarter ADR-014](https://github.com/host39/headquarter/blob/main/docs/adr/014-no-traffic-logs.md)).
- **#22 is dropped.** An administrator does not tell private traffic from exit traffic by looking at traffic. What an administrator may see is configuration and state: which exit node a device uses and whether it is online (the Tailscale or Headscale admin view, Headquarter's `net.tailnet` row), never what went through it.
- **Tailscale's own network flow logs stay off.** ZTNET never turns on hosted Tailscale's network flow logging, and `ztnet-mcp` ([ADR-002](002-read-only-admin-mcp.md)) has no tool that reads it.
- **Firewall Activity stays on the device.** Under [ADR-011](011-core-and-optional-agents.md), the firewall owns its local Activity and ZTNET does not collect it. During the migration, the per-app firewall's Activity ([ADR-003](003-firewall-enforcement.md)) records blocked attempts so the member can see why an app fails. It stays on the device, capped at 1000 entries and 7 days, and is never sent anywhere. On Linux it is read from an nftables `log group` (netlink to the helper), not from the kernel log, so it does not reach the journal.

## Consequences

### Positive

- Members can trust that their browsing is not visible to the administrator through ZTNET.
- Nothing to store, cap or secure for traffic data, which also suits small routers.

### Negative

- An administrator cannot confirm from ZTNET that a router's chosen interface really leaves through the exit. #15 proves routing with its own test on the router instead.

### Other Programs' Logs

- The rule is that ZTNET never builds or turns on traffic logging itself. System logs that the bundled Headquarter agent collects (the journal on Linux, `logread` on OpenWrt) stay as they are, even when another program such as `tailscaled` writes a line about a connection there; the owner confirmed on 2026-12-20 that those lines are not filtered.
