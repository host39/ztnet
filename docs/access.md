# Access, DNS and Exit Nodes

ZTNET uses the control server's own access policy, DNS settings and exit node approval, on hosted Tailscale and on Headscale alike ([ADR-006](adr/006-connectivity-access-dns-exit.md)). This page says what to set on the server and what the clients do by default.

## Access Policy

[`spec/policy/policy.hujson`](../spec/policy/policy.hujson) is the reference policy. Replace the example addresses with your people and the lab port with your own, keeping the `tests` block in step.

| Role | Group | Reaches | Exit nodes |
| --- | --- | --- | --- |
| Admin | `group:admins` | Every device | May use any |
| Member | `group:members` | Their own devices and every port of the lab services (`tag:lab`) | May use |
| Restricted | `group:restricted` | Port 443 of the lab services, nothing else | May not use or see |

Lab services, exit nodes and routers are tagged devices: sign them in with an auth key that carries the tag (`tag:lab`, `tag:exit`, `tag:router`); only admins own those tags. Tagged lab and exit devices start no connections of their own. A router reaches the lab services and nothing else, because everything on its home network reaches the tailnet as the router; its `192.168.0.0/16` routes are approved on joining. With a policy that allows everything, a tag changes nothing. Only a `tag:exit` device's exit offer is approved, automatically; an untagged device that offers itself as an exit stays unapproved.

| Server | Apply the policy |
| --- | --- |
| Hosted Tailscale | Admin console, Access controls: paste the file and save. The `tests` block runs on save. |
| Headscale | `policy.path` in the server config (`mode: file`), or `headscale policy set --file policy.hujson`. `headscale policy check --file policy.hujson` runs the tests against the devices that exist; a person with no device yet fails their test until they join. |

An exit node carries internet traffic only: it never forwards to its own connected networks, and `autogroup:internet` leaves out private address ranges. To let members reach a LAN behind a router, the router advertises that subnet ([docs/openwrt.md](openwrt.md)); add the subnet as a destination for the roles that should reach it, and, for a subnet outside `192.168.0.0/16`, an `autoApprovers.routes` entry for `tag:router`.

An exit node that leaves through ProtonVPN: [docs/exit-proton.md](exit-proton.md).

## DNS

DNS is set on the server, and clients accept it by default (upstream's "Use Tailscale DNS" switch on Android, `--accept-dns` on Linux; the router serves tailnet names to its LAN, [docs/openwrt.md](openwrt.md)).

| Server | Where |
| --- | --- |
| Hosted Tailscale | Admin console, DNS: MagicDNS, global nameservers, split DNS |
| Headscale | `dns:` in the server config: `magic_dns`, `base_domain`, `nameservers.global`, `nameservers.split`, `search_domains`, `extra_records` |

## LAN Access Through an Exit Node

ZTNET clients keep the local network reachable while an exit node carries internet traffic; upstream turns this off by default.

| Client | Default | Turn it off |
| --- | --- | --- |
| Android | Set at each sign-in; an automation intent that selects an exit keeps it on unless it passes `allowLanAccess=false` | Local Network Access on Home or in Settings, until the next sign-in |
| Linux | `ztnet setup` runs `tailscale set --exit-node-allow-lan-access=true` | `tailscale set --exit-node-allow-lan-access=false` |
| OpenWrt router | Not applicable: the router binary has no exit node support ([ADR-005](adr/005-openwrt-router-component.md)) | |

## SSH and File Sharing

Both stay off. The reference policy has no `ssh` section, so Tailscale SSH accepts no one. Turn file sharing off with the file sharing setting in the hosted Tailscale admin console or with `taildrop.enabled: false` in Headscale's config.

## Test

`sudo scripts/test-policy.sh <tailscaled> <tailscale> <headscale> <ztnet-firewalld>` runs the reference policy on a local Headscale with five real devices (admin, member, restricted member, a tagged lab service and a tagged exit) in network namespaces. It checks that Headscale accepts the policy and its tests pass, every allowed and denied path, that only admins and members may use the exit, that an untagged device's exit offer stays unapproved, and that a member using the exit reaches the internet through it and its home LAN directly, losing the LAN once LAN access is off. It also joins one more device through the desktop app's connection ([docs/desktop.md](desktop.md)). CI runs it on every pull request ([docs/dev.md](dev.md)).
