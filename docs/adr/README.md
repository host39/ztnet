# Architecture Decision Records

| ADR | Decision |
| --- | --- |
| [001](001-upstream-and-headscale-compatibility.md) | Thin layer over upstream Tailscale, linear sync commits, hosted Tailscale and Headscale support, no ZTNET admin UI |
| [002](002-read-only-admin-mcp.md) | Read-only administration through `ztnet-mcp`: Tailscale API shape, read-only OAuth client, Headscale once 0.30 is stable |
| [003](003-firewall-enforcement.md) | Per-app firewall on Linux (own nftables table, root helper) and Android (inside the VPN service), fail closed, always-open tailnet and LAN; no firewall on macOS |
| [004](004-no-traffic-logs.md) | No network traffic logs from any router or device; #22 dropped; firewall Activity stays on the device |
| [005](005-openwrt-router-component.md) | Router component: upstream tailscaled slimmed with upstream's build tags (no log upload, no flow logs), fw4 and dnsmasq own firewall and names, 16 MB routers first |
| [006](006-connectivity-access-dns-exit.md) | Connectivity, access, DNS and exit controls come from the control server and upstream clients: a reference policy with its own tests, a real-device test, LAN access on by default |
| [007](007-provider-exits.md) | ProtonVPN through a proton-pack container in the lab that is also a tailnet exit node; no provider code in ZTNET; Mullvad out of scope; client-side provider exits not chosen |
| [008](008-pause-on-trusted-networks.md) | Pause on trusted networks (or only the exit node off at home) on Android and Linux, router check by TLS key pin, one shared decision, wake-ups only while paused |
| [009](009-windows-app-and-firewall.md) | Windows: one service with persistent filters in the Windows Filtering Platform, no driver, the official Tailscale app for the network, the Linux window, an unsigned installer |
| [010](010-macos-app.md) | macOS: the Linux window without the firewall, no service and nothing as root, the official Tailscale app for the network, a disk image without a developer account |
| [011](011-core-and-optional-agents.md) | Independent ZTNET core, Palladium firewall, Headquarter reporting and Proton Pack. Linux and Android migrate first, and the Windows migration awaits the owner. |
