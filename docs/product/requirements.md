## The product

ZTNET provides a straightforward private network for a home lab. Clients should work with the owner's current Tailscale setup and a possible self-hosted Headscale setup. Its value is a simpler member experience and useful home-lab controls without weakening the security properties the lab relies on.

## Member and administrator journeys

- An invited member enters the server address and a token supplied by the administrator. If approval is required, they see that the request is pending. Once approved, they can tell whether their device is connected, see their own relevant network details, and connect or disconnect without seeing the rest of the topology or administering anyone else's device.
- An administrator issues invites, sees and approves devices where applicable, and controls which devices can communicate and who can offer or use an exit node. Preserve private access to lab devices across networks, local-LAN access where allowed, and DNS behavior that users can understand and configure. An admin-facing service can be available to Copilot for read-only inspection first; changing settings through it is a separate permission decision.
- On an explicitly configured trusted home network that already routes to the lab, the phone or desktop should not burn power keeping a redundant tunnel running. On leaving, it should resume the enabled protection automatically. A deliberate user disconnect should remain a disconnect. This automation is not meant for a stationary router.

### Additional project details

- Android, iOS, Linux desktop (with UI), macOS and Windows: enter server address and administrator-issued token; show pending approval when required, own IP, online status and connect/disconnect. Do not expose the entire network to ordinary users. Support hosted Tailscale and Headscale.
- Preserve private device-to-device reachability across networks, exit nodes, per-device/access controls, permission to use or advertise an exit, configurable DNS and local-LAN reachability (on by default). Leave Tailscale SSH and file sharing out of the minimal client scope.
- Automatically suspend the client VPN on a configured trusted home network already covered by the router; if the VPN was enabled, restore it when leaving for mobile data or another network. Apply on mobile and suitable desktop clients, not routers. Keep VPN/DNS background handling reliable and battery-efficient; consider native implementation where needed.
- Expose the Headscale admin surface to Copilot through a read-only MCP interface first; consider explicitly permissioned writes later.

## Optional controls

- Use the firewall independently of the private network, together with it, or not at all. On a supported phone, a user can block mobile data or Wi-Fi for an app, limit it to chosen destinations, review connection attempts when deciding what to allow, or let an app use ordinary internet routing instead of the configured exit. Put intelligible choices ahead of feature breadth. Extend to desktop only where the platform can honor the behavior reliably.
- An optional exit provider can handle internet traffic outside the private network without breaking access to home-lab addresses. Mullvad and ProtonVPN are the candidates to evaluate. Fastest-server or country choice matters if the integration proves viable. Do not build an assortment of providers just to maximize a list.

### Additional project details

- Separate firewall-only, network-only and combined modes. On Android first, support per-app Wi-Fi/mobile-data blocks, IP/domain allowlists, visible connection attempts for limited apps with allow/block controls, and per-app routing outside an exit node. A separate firewall bypass toggle may be redundant if full Wi-Fi/LTE access is allowed. Consider other systems where supported, using RethinkDNS and OpenSnitch as references without copying their complexity. Provide client DNS controls where applicable.
- Optional Mullvad and ProtonVPN integration for internet traffic outside the tailnet while keeping tailnet routes. Treat them as virtual exits, not devices running tailnet software. Research CLI/account/API and protocol support, desktop/mobile feasibility, Mullvad's Tailscale integration and Headscale compatibility, and fastest server/country selection. IVPN was mentioned, not committed.

## Router experience and scope

Allow a small OpenWrt router to join the network and make local routes/services reachable without slowing routine routing. Where useful, let a chosen interface use an outbound exit without diverting private network access. Acting as an exit itself is lower priority. Evaluate shared installation with Headquarter before committing to separate device components. Tailscale SSH, general file sharing and replacing upstream security-sensitive behavior are not requirements for this product.

### Additional project details

- The repository is now named ZTNET (Zero Trust); the earlier code included a copy of the Tailscale Android app. Align any remaining product and code references without disrupting existing work. Research upstream compatibility and how to stay current: a lightweight UI over upstream components, a synced fork/submodule, or a Rust server only if protocol/security research justifies it. Verify whether Headscale now has an admin UI before building one and a separate admin phone client.
- Before either ZTNET or Headquarter starts, decide the shared device component. Working preference: Headquarter-only install for monitoring alone; ZTNET install does both when both are wanted. Also evaluate the reverse or a third shared component; minimize setup/footprint, especially on OpenWrt.
- Investigate why upstream is heavy on small routers; build the minimum needed to join, advertise local addresses/routes, and resolve/reach private services through the router. Using the router itself as an exit is low priority. Optionally send non-tailnet traffic on a chosen interface through another device, an approved provider or a WireGuard tunnel if feasible. Validate real flash/RAM budgets rather than treating the spoken memory examples as settled.

## What to validate

An invited phone reaches a private lab service away from home, saves power on the trusted home network, and reconnects on leaving. A restricted member cannot reach unauthorized devices. A small router continues its main workload, and an administrator can tell the difference between private and internet exit traffic.
