# Features

## Scope and Shared Rules

ZTNET is a private-network client for members of a hosted Tailscale or self-hosted Headscale tailnet. The control server owns authentication, enrollment, authorization, DNS and route approval. Members see their own device plus available exits; administrators manage the tailnet through the control server separately. Linux headless and desktop packages, Android variants, Windows desktop, macOS desktop and an OpenWrt package have the platform differences below. Palladium, Headquarter and Proton Pack are optional and independently usable. ZTNET keeps connection status history separate from locally retained firewall activity and adds no traffic telemetry upload. Upstream Android diagnostic client logging is on initially and can be switched off in More Settings unless the device is managed. Hosted Tailscale administrators control upstream flow logging, independently of ZTNET.

## Feature Index

| ID | Outcome | Status |
| --- | --- | --- |
| [F-001](#f-001-join-a-network-and-wait-for-admission) | Join a network and wait for admission | Supported |
| [F-002](#f-002-inspect-and-control-only-the-member-device) | Inspect and control only the member device | Supported |
| [F-003](#f-003-restrict-peer-and-exit-visibility-through-control-server-roles) | Restrict peer and exit visibility through control-server roles | Supported |
| [F-004](#f-004-select-an-exit-and-retain-local-access) | Select an exit and retain local access | Supported |
| [F-005](#f-005-use-tailnet-or-local-dns) | Use tailnet or local DNS | Supported |
| [F-006](#f-006-verify-a-home-network-before-applying-trusted-behavior) | Verify a home network before applying trusted behavior | Supported |
| [F-007](#f-007-pause-the-tunnel-or-exit-at-home-and-resume-on-leaving) | Pause the tunnel or exit at home and resume on leaving | Supported |
| [F-008](#f-008-surface-optional-parts-without-installing-them) | Surface optional parts without installing them | Supported |
| [F-009](#f-009-enroll-a-separate-headquarter-agent-from-setup) | Enroll a separate Headquarter agent from setup | Supported |
| [F-010](#f-010-enroll-headquarter-directly-from-android) | Enroll Headquarter directly from Android | Supported |
| [F-011](#f-011-configure-homeaway-behavior-for-proton-with-other-components) | Configure home/away behavior for Proton with other components | Required |
| [F-012](#f-012-protect-android-traffic-using-the-full-variant) | Protect Android traffic using the Full variant | Supported |
| [F-013](#f-013-inspect-and-edit-linux-application-rules-with-palladium) | Inspect and edit Linux application rules with Palladium | Supported |
| [F-014](#f-014-inspect-linux-saved-and-effective-container-policy) | Inspect Linux saved and effective container policy | Supported |
| [F-015](#f-015-browse-local-palladium-device-history) | Browse local Palladium device history | Supported |
| [F-016](#f-016-apply-windows-network-protection-through-the-installed-service) | Apply Windows network protection through the installed service | Supported |
| [F-017](#f-017-manage-palladium-container-policies-from-linux) | Manage Palladium container policies from Linux | Required |
| [F-018](#f-018-migrate-windows-to-independent-palladium-enforcement) | Migrate Windows to independent Palladium enforcement | Required |
| [F-019](#f-019-export-a-private-configuration-archive) | Export a private configuration archive | Supported |
| [F-020](#f-020-validate-and-restore-without-replacing-identity) | Validate and restore without replacing identity | Supported |
| [F-021](#f-021-restore-linux-versioned-palladium-policy-with-confirmation) | Restore Linux versioned Palladium policy with confirmation | Supported |
| [F-022](#f-022-join-and-maintain-openwrt-lan-routing) | Join and maintain OpenWrt LAN routing | Supported |
| [F-023](#f-023-read-hosted-tailnet-administrative-data-through-mcp) | Read hosted tailnet administrative data through MCP | Supported |
| [F-024](#f-024-offer-a-homelab-proton-pack-exit-node) | Offer a homelab Proton Pack exit node | Supported |
| [F-025](#f-025-select-one-direct-proton-option-in-the-client) | Select one direct Proton option in the client | Required |
| [F-026](#f-026-use-an-updated-destination-policy-contract-in-android-full) | Use an updated destination-policy contract in Android Full | Required |

## Join and Use the Private Network

### F-001 Join a network and wait for admission

**Supported** on the member UI and respective Linux/OpenWrt setup commands. Select hosted Tailscale or an operator's Headscale server, provide a device name and an invite/auth key, or use browser sign-in where available. Android warns on an HTTP server address. File or standard-input options allow CLI enrollment without printing keys or including them in process arguments. On a control server with separate approval, show waiting until approval, then connect as the chosen device. A bad or expired key never grants access. Stable Headscale 0.29 allows administrator registration of a pending URL or direct enrollment with an issued pre-auth key; the 0.30 beta's independent post-registration approval is a different flow.

### F-002 Inspect and control only the member device

**Supported**. Home shows intentional on/off state, current reason, own address, available exit information, and supported controls. Disconnect keeps the existing enrollment so reconnect does not create a new device. Sign Out or Leave Network ends enrollment. Show recent connection changes locally, up to 100 on Android. Use Settings for device name, DNS, appearance and hints. Desktop supports a tray with connect, Pause At Home, own address, exit picker and shortcuts; closing a tray-enabled window leaves the tray and background services running. Search locates local pages and settings without an AI network dependency. The UI omits other members' devices and topology.

### F-003 Restrict peer and exit visibility through control-server roles

**Supported** using the reference access policy. Administrators reach all devices and can use approved exits. Members reach their own devices and tagged lab services and can use exits. Restricted members reach only port 443 of lab services and cannot see or use exits. Administrators own lab, exit and router tags. Approve advertised exits only from tagged exit devices; an unapproved offer is unusable. The reference router can reach lab services and advertise approved LAN ranges. Verify both directions when hiding peers, since a device allowed to initiate to a member can appear in that member's upstream peer list. Tailscale SSH and Taildrop are outside the reference configuration.

### F-004 Select an exit and retain local access

**Supported**. Pick None or a permitted exit from the available nodes, with measured latency where available. Private destinations keep their tailnet routes and ordinary internet traffic uses the selected exit. Local LAN access is on by default through an exit; switch it off independently on clients that expose the setting. On Android new sign-in restores that default, and exit automation keeps it unless explicitly disabled. The small OpenWrt binary neither advertises an exit nor uses an exit.

### F-005 Use tailnet or local DNS

**Supported**. Tailnet DNS starts accepted on ordinary members and is configurable in the client. The control server supplies MagicDNS, search domains, global resolvers and split DNS. Disable tailnet DNS to use local resolution behavior while preserving private connectivity. On OpenWrt, tailnet names are exported to the LAN resolver instead of changing the router's upstream resolver. A LAN client can resolve a published tailnet name without installing ZTNET.

## Trusted Networks and Optional Components

### F-006 Verify a home network before applying trusted behavior

**Supported** on Android, Linux, Windows and macOS. Save a name, optional SSID and HTTPS router check, pinning the router's TLS key at enrollment. By default check the gateway HTTPS port 443 over the physical network, with IPv4 or IPv6 support where available. A cloned SSID, changed TLS key, silent router or mobile data does not match. A computer check is bounded to five seconds. A replacement router or certificate key requires adding the trust entry again. Android needs applicable OS location access to obtain the SSID while paused. OpenWrt uses no trusted-network automation.

### F-007 Pause the tunnel or exit at home and resume on leaving

**Supported**. Pause At Home is separate from the member's on/off switch. In Pause mode an enabled tunnel suspends at home and resumes away; in Exit Node Off mode the tunnel remains connected, but the selected exit waits at home and returns away. Turning Pause At Home off while at home reapplies the member's current on state. Manual off persists after leaving, rebooting and changing the trusted setting. Keep an enrolled Headquarter service and enabled Palladium firewall independent of the pause. Persist the pause before stopping the tunnel; if storage is full, leave the tunnel up. While paused, desktop allows eight seconds for IPv4 to arrive on an IPv6-only transition.

### F-008 Surface optional parts without installing them

**Supported**. Linux desktop Settings shows optional Headquarter and Palladium paths, installation or permission hints, and a disabled Proton choice when unavailable. Hide Optional Integration Hints suppresses unavailable-component hints without hiding installed capabilities. Windows uses its current firewall service and macOS has no firewall. ZTNET runs with every optional service absent.

### F-009 Enroll a separate Headquarter agent from setup

**Supported** on Linux and OpenWrt when a release pin and package are available. Supply the Hub device listener and a token from a private file or standard input. Join the network first, then verify and install the pinned agent or recognize a matching installed package, preserve existing configuration and enrollment, and start the agent. Only one of the network and enrollment secrets may use standard input. Missing package or empty release pin produces a bounded setup error; network-only setup is independent. The agent owns its own identity and shares permitted tailnet state and log sources, including journal or logread. On OpenWrt it can perform `tailnet.refresh` after the owner enables it. Turning off ZTNET does not remove the agent.

### F-010 Enroll Headquarter directly from Android

**Supported** on Android 12 or later in With Headquarter and Full builds that opt in to the shared Headquarter agent. Use the Headquarter Connection section in Settings to enroll with a code, review sharing or disconnect. The first report uses a read-only enrollment. ZTNET warns when the standalone Headquarter app is installed so the member can choose one app for reporting. The agent schedules consented reports independently of the private network tunnel, including when it is off. Android restores the reporting job after reboot, and reports require a reachable hub. Plain remains a network-only build.

### F-011 Configure home/away behavior for Proton with other components

**Required**. Consolidate the agent behavior in one home/away settings view including an eligible direct Proton option. Preserve the member's manual off choice, and explain why enabled firewall and Headquarter services continue at home and away. An ordinary Proton-backed exit node already follows F-007.

## Local Firewall Surfaces

### F-012 Protect Android traffic using the Full variant

**Supported**. Android Plain and With Headquarter provide the network and upstream split tunnelling, while Full includes Palladium's firewall in the single Android VPN service. Start network-only, firewall-only without joining a tailnet, or combined. In Full choose per-application allow, block or allow only specified destinations and Wi-Fi/mobile restrictions where available. Split tunnelling becomes Skip Exit Node while the firewall is on. Turning ZTNET off in the app or using the launcher Disconnect shortcut stops the tunnel and leaves firewall protection active. Turning it off using the Quick Settings tile or notification stops both, and the Firewall screen reports that state. Public CONNECT_VPN and DISCONNECT_VPN intents control the tunnel, and USE_EXIT_NODE selects or clears its exit. These intents cannot turn the firewall off. Android revoking VPN permission updates the service status. Local Firewall pages show eligible app/rule and blocked activity information; the connection history stays separate. All variants share the application ID and comparable version codes. An update signed by the same key preserves account, network and trust settings and returns saved firewall rules when switching back to Full. Without the optional agent, Plain and With Headquarter support Android 8 or later, and Full needs Android 10 or later. Builds that include the agent need Android 12 or later. Verify a public disconnect leaves a Full firewall rule active, then a notification stop changes its protection status.

### F-013 Inspect and edit Linux application rules with Palladium

**Supported** when an eligible Palladium service is installed and local permissions allow access to its socket. Search user/system apps or register an executable path, resolve symlinks and report unsupported scripts or snaps. Edit supported app modes and per-app exit choices; modes the ZTNET UI cannot edit are labeled as managed in Palladium. Opening a terminal child normally uses the terminal policy; launch a registered executable with its own policy using the Palladium-backed integration. Firewalls retain their configuration and continue when the ZTNET window closes. No Palladium service or missing access shows a useful status instead of a false protection state.

### F-014 Inspect Linux saved and effective container policy

**Supported** through the local version 2 Palladium interface. With policy-read access, view saved rules, current target identity, enforcement coverage and pending changes separately. Host status additionally needs status-read access. Repeated names are distinguished by target IDs. When inventory is unavailable, show saved/pending rules with the limitation. Read-only inspection does not claim saved container rules are enforced.

### F-015 Browse local Palladium device history

**Supported** on Linux when the service exposes scoped Activity with incremental support. Activity-read permits redacted pages, destination-read separately permits destinations. Search/filter locally, read older pages and refresh from newest. Leaving the view clears temporary state. Permission denial, incompatible daemon, timeout and unavailable service have distinct results. This history remains device-local; the tailnet Activity page shows connection changes only.

### F-016 Apply Windows network protection through the installed service

**Supported**. The unsigned administrator installer supports Windows 10 or 11 x64 and installs the privileged firewall service and nonprivileged UI. Private networking additionally needs official Tailscale. Run the firewall alone without it. Rules identify normal executables by full path or Store apps by package identity. The service retains filters across reboots and crashes. Uninstall removes them and keeps saved rules unless Delete The Application Data is selected. Changes from Remote Desktop, SSH or scheduled tasks revert after 60 seconds unless confirmed, including remote restore. The shared Microsoft Edge WebView2 process needs its own rule, which applies to every application using it. Per-app blocking cannot independently stop that shared process. The UI explains this for known WebView2 programs and Store apps. The rules follow recognized executable version folders within a second and updated Store package identities within 15 seconds. Hosts can normally be administered by users signed in locally. Skip Exit Node is unavailable and rejected by CLI. A DNS-backed rule can take effect after a first lookup, so a first attempt to an unfamiliar subdomain may fail before a later allowed attempt. macOS offers the network client without firewall controls. Verify that blocking a WebView2 host alone leaves shared WebView2 traffic governed by its own rule, and that an unconfirmed remote edit restores prior rules after 60 seconds.

### F-017 Manage Palladium container policies from Linux

**Required**. For locally authorized editors, show the target and revision, preview an eligible change and confirm or roll it back using the current same-session permission. Inventory, stored policy and enforcement coverage remain separate; a stale instance, denied role or unsupported daemon refuses the edit. F-014 provides the current read-only surface.

### F-018 Migrate Windows to independent Palladium enforcement

**Required**. Once the separate Windows service is available, use Palladium locally under its own permission model. Upgrades must migrate compatible settings and clean up old ZTNET-owned filters safely. A Windows member must still connect to the tailnet without installing Palladium. F-016 remains the present behavior.

## Backup, Restore and Maintenance

### F-019 Export a private configuration archive

**Supported** across Android, Linux, Windows and macOS. Standard JSON uses `ztnet-backup` version 1 and identifies its platform. The file includes eligible saved firewall preferences, trusted network names and checks, DNS, exit choice, server, LAN access and accepted routes. Omit account credentials, node keys, enrollment state, connection/Activity history, Headquarter state and unsupported variant data. Android uses the system file picker, Linux writes a private new file or stdout, and Windows/macOS use desktop or CLI files. On Android, Plain marks rules unavailable; on Linux no authorized available daemon means no firewall document.

### F-020 Validate and restore without replacing identity

**Supported**. Preview before applying; reject unknown versions, fields, damaged archives or another platform before modifying settings. Warn and skip a missing exit or different control server while signed in. Restore may set the control server when signed out, but it does not rejoin the tailnet. Refuse a restore changing how a currently paused network behaves. Recover original settings if an ordinary step fails. A missing or unavailable Android policy section preserves the Full variant's existing rules, while an explicit empty list clears them. Network-only Android variants can skip a valid explicitly versioned Full policy while restoring compatible network settings.

### F-021 Restore Linux versioned Palladium policy with confirmation

**Supported** for the implemented revisions and types. Version 2 archives retain supported confirmed application and container rules but omit live bindings and approval credentials. The desktop shows read-only preview; interactive root CLI import requires network/trusted settings already matching, current verified bindings, and eligible rule types. Approve locally; when Palladium creates a trial, type keep in the same terminal before its deadline (within 60 seconds) or it rolls back. An omitted existing container rule requires separate removal, and disappeared instances refuse import. A missing reply is reconciled against saved rules when possible and is never automatically retried. Further policy revisions and older-client round trips require compatibility coverage.

### F-022 Join and maintain OpenWrt LAN routing

**Supported**. Install the slim package in place of an overlapping upstream OpenWrt package. With an authorized router tag, start procd services, advertise LAN routes, use a dedicated fw4 zone for tailscale0 forwarding and publish tailnet names with dnsmasq. The control server must approve routes. Apply reloads saved UCI settings; refresh updates names; off disables the service and cleans up its firewall and resolver changes. Uninstall preserves UCI and state, including node identity. OpenWrt sysupgrade backups include the router node key and other router secrets, unlike the desktop/mobile ZTNET archive. Restore only to the intended router so it rejoins as the same device. Use the exported full hostnames; the resolver retains the first accepted suffix until setup runs again, refreshes every 15 minutes by default, and does not forward lookups for that suffix upstream. A small router should continue ordinary LAN routing when joined. Measure actual footprint separately before choosing hardware. An optional Proton Pack package already supports per-LAN internet egress, for example a guest network. Tailnet and other router networks keep their earlier private route precedence. The chosen network loses internet when Proton is down and IPv6 internet stays refused because the tunnel is IPv4-only. Its default tunneled DNS cannot resolve local or tailnet names; setting its DNS option to 0 sends queries by the ordinary uplink. With Proton down, verify guest internet fails while the ordinary LAN and eligible private routes remain usable.

## Administration and Internet Egress

### F-023 Read hosted tailnet administrative data through MCP

**Supported** for an administrator's authorized OAuth client on hosted Tailscale. Read devices, one device and its routes, users, access policy, DNS and tailnet settings over stdio. Request only enabled upstream read scopes and issue only GET requests, enforcing tailnet scoping for individual devices. An invalid scope or token yields an error without exposing credentials. Headscale 0.29 has no compatible API, and stable Headscale 0.30 coverage awaits evaluation. MCP writes are outside the current scope.

### F-024 Offer a homelab Proton Pack exit node

**Supported** as a Docker Compose or Podman Quadlet deployment. One enrolled exit per country uses the broker's selected Proton server; official Tailscale advertises it under assigned permissions. Clients select it like other exits. Private traffic remains on its private route. If Proton disconnects, forwarded internet and exit DNS stop, and after about three minutes of missing responses the exit is withdrawn until healthy. The exit joins only after the first healthy Proton connection. Expired Proton sessions require operator sign-in again.

### F-025 Select one direct Proton option in the client

**Required**. Offer one Proton entry, disabled until an available supported provider exists. On Linux, use the signed-in official CLI or an eligible Proton Pack service and show countries the selected backend offers. On Android, use the agreed default route and expose the selected countries. ZTNET never accepts the Proton password. Verify switching among no exit, a tailnet exit and Proton leaves private addresses reachable and only one internet egress selected.

### F-026 Use an updated destination-policy contract in Android Full

**Required**. Build the Full variant with the reviewed compatible newer Palladium destination policy. Verify existing application rules, versioned backups and permitted destinations keep their meaning through an upgrade. Plain and Headquarter continue to restore compatible network settings without an active firewall engine.

## Open Questions

- F-001 and F-023. Recheck post-registration approval, MCP scope and behavior on stable Headscale 0.30. Verify current Android release enrollment on real phones against both control servers.
- F-009 and F-022. Verify real router flash, RAM, throughput and source compatibility, and select which router classes can carry the optional agent. Per-interface steering to a general tailnet exit and acting as an exit are unsettled. Proton Pack per-LAN routing follows F-022.
- F-004, F-011 and F-025. Decide how Android reaches Proton, how a desktop discovers a compatible Proton Pack broker and country list, how remote clients renew while the lab is unavailable, and which paid-account and kill-switch combinations work.
- F-014 through F-018, F-021 and F-026. Set the windows migration timing, target policies supported in each client, backup compatibility across older applications and upgraded engines, and local-to-Headquarter live management scope.
- F-007 and F-012. Real-world battery, VPN handoff, exit routing and Android coexistence need device evidence beyond mocked or emulated cases.
