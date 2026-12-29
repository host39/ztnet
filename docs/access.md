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

## Headscale Administration and Member Visibility

Use the Headscale CLI for routine administration. If operators need a browser, Headplane can handle manual registration on stable Headscale. Give the console only to administrators and keep the Headscale API key on the server. Tailnet ACL groups control connectivity. Headplane roles control access to the console and are configured separately.

| Version evaluated | How an administrator enrolls a device |
| --- | --- |
| [Headscale 0.29.9, stable](https://github.com/juanfont/headscale/releases/tag/v0.29.9) | A new client without a pre-auth key shows a registration URL. The administrator registers that request with `headscale auth register --auth-id <id> --user <user>` or the management API. An auth key issued for the client can enroll it directly. |
| [Headplane 0.8.4, stable](https://github.com/tale/headplane/releases/tag/v0.8.4) | In Machines, choose the manual registration option, paste the registration URL and select the owner. Headplane calls `/api/v1/node/register`. Its route approval control concerns advertised routes. [Registration source](https://github.com/tale/headplane/blob/v0.8.4/app/routes/machines/machine-actions.ts#L29-L60) · [Headscale API calls](https://github.com/tale/headplane/blob/v0.8.4/app/server/headscale/api/resources/nodes.ts#L66-L91) |
| [Headscale 0.30.0-beta.1, prerelease](https://github.com/juanfont/headscale/releases/tag/v0.30.0-beta.1) | With `node.device_approval: true`, a device that joins with an ordinary auth key or OIDC waits for approval. Use `headscale nodes list --filter approved=false` and `headscale nodes approve <node>`, or the authenticated v2 API. Approval applies to all nodes registered from the same device. The `/admin` page gives CLI instructions. Headplane 0.8.4 does not implement this post-registration approval action. |

Headplane's `member` role grants no console access. Both `viewer` and `auditor` can read the entire machine inventory and generate their own auth keys, so reserve those roles for operators who need that access. Headplane's Machines loader checks the role on the server before reading the inventory. [Role definitions](https://github.com/tale/headplane/blob/v0.8.4/app/server/web/roles.ts#L71-L104) · [Machines loader](https://github.com/tale/headplane/blob/v0.8.4/app/routes/machines/overview.tsx#L34-L59)

For OIDC, have a trusted operator sign in first to become owner. Later users default to `oidc.default_role: member`. If you set `oidc.role_claim`, a valid claim takes precedence and updates existing non-owner roles on their next sign-in. Map the claim from administrator-controlled identity-provider groups. [Headplane OIDC configuration](https://github.com/tale/headplane/blob/v0.8.4/config.example.yaml#L292-L304)

In a disposable loopback test with Headscale 0.29.9 and Tailscale 1.106.6, the anonymous inventory request was denied and authenticated manual registration admitted a waiting client. With the reference ACL, an ordinary member and a restricted member were absent from each other's client peer lists. Both saw the admin device because the policy allows it to initiate connections to them. To hide a peer from a client's network map, keep the devices apart in both directions. Headplane's role checks do not change the network map.

A separate Headscale 0.30.0-beta.1 test confirmed that `/admin` serves only instructions while device approval is enabled and returns HTTP 404 while it is disabled. A client with an ordinary auth key appeared in the pending list and reached the connected state after an administrator approved it through the CLI.

To verify a browser deployment, run both stable releases on a disposable tailnet with a separate session for each role:

1. As an admin, register a fresh client from its registration URL and verify it becomes connected under the chosen owner.
2. With a Headplane `member` account and a signed-out session, verify that opening Machines returns no node metadata and registration is denied. Confirm that a `viewer` sees the inventory so the result distinguishes the two roles.
3. Join separate admin, member and restricted clients under the reference policy. Compare their `tailscale status --json` peer lists and verify the exit route visibility and access checks in [the policy fixture](../scripts/test-policy.sh).

A local Headplane 0.8.4 browser test also verified administrator sign-in with a disposable API key, manual registration under the selected owner, and redirect to sign-in for a signed-out Machines request. With proxy authentication, the owner saw the inventory and a `member` received an error page without device metadata. Verify the chosen identity provider's sign-in and role mapping before adopting Headplane. [ZTNET #8](https://github.com/host39/ztnet/issues/8)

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
