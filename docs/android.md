# The Android App

The member's screens on Android (#9, #10) follow the design in [#17](https://github.com/host39/ztnet/issues/17). Under them runs the official Tailscale client ([ADR-001](adr/001-upstream-and-headscale-compatibility.md)); what differs from upstream is in the [README](../README.md#our-custom-changes).

## What Each Screen Does

| Screen | What it does |
| --- | --- |
| Join A Network | Server type, server address, invite token and device name, with a warning for an `http://` address; or a sign-in in the browser; or Use Only The Firewall, without any network |
| Waiting For Approval | Shown until the administrator approves the device; it then connects by itself |
| Home | The on/off switch, Pause At Home once a network is trusted, with the reason for the current state, the device's own address, exit node, trusted networks, local network access, DNS and a firewall summary. No other device is shown |
| Exit Node | None, or an exit node the administrator allows, with its latency |
| Trusted Networks | The networks where ZTNET pauses, or only turns the exit node off ([trusted-networks.md](trusted-networks.md)) |
| Firewall, App Rule | User Apps (what the member installed), System Apps (what came with the phone, also when updated since) or both; Network, Firewall or Both; Wi-Fi, mobile data, Skip Exit Node and destinations for each app ([firewall-android.md](firewall-android.md)) |
| Activity | Blocked attempts of the last seven days with Allow, and the latest 100 connection changes. Allowed traffic is not recorded ([ADR-004](adr/004-no-traffic-logs.md)) |
| Search | Apps, destinations and settings; for an app also why it is blocked, answered from the phone's own rules and attempts |
| Settings | DNS, theme and accent, Back Up and Restore ([backup.md](backup.md)), device name, leaving the network; More Settings opens upstream's own settings |

With ZTNET off, a firewall with rules keeps running: only the tunnel stops. Turning ZTNET off from the Quick Settings tile or the notification stops both, and the Firewall screen then says so.

## What Other Apps Can Switch

Any app on the phone, such as an automation tool, can send these intents. None of them turns the firewall off.

| Intent | Effect |
| --- | --- |
| `com.tailscale.ipn.CONNECT_VPN` | Turns ZTNET on, also when you turned it off |
| `com.tailscale.ipn.DISCONNECT_VPN` | Turns ZTNET off. While the firewall is on, only the tunnel stops and the rules keep holding. The Disconnect shortcut of the app's icon does the same |
| `com.tailscale.ipn.USE_EXIT_NODE` | Changes the exit node, or turns it off |

Where the design and the app differ:

- Search has no Ask AI tab, because no model runs on the phone and rules and attempts are not sent anywhere. The answer about an app comes from fixed rules.
- Activity has no Allowed filter ([ADR-004](adr/004-no-traffic-logs.md)).
- Mullvad and ProtonVPN are not in the exit list; ProtonVPN is an exit node of the lab ([ADR-007](adr/007-provider-exits.md)).
- DNS servers are set by the administrator, so there is no list to add to.

## Diagnostic Logs

The Tailscale client that ZTNET is built on uploads diagnostic logs of itself to Tailscale. This is on from the start. With Headscale the upload stopped once the device had joined. An administrator of a hosted Tailscale network can turn on network flow logs, which travel the same way ([ADR-004](adr/004-no-traffic-logs.md)). The switch is **Remote client logging** under Settings, More Settings. A device that an organisation manages cannot turn it off.

## Code

| Path under `apps/apk/android/src/main/java/io/github/host39/ztnet/` | Role |
| --- | --- |
| `ui/` | The screens, plain Compose without Android classes: `MemberState` in, `MemberActions` out. `Model.kt` holds the rules the screens share and has unit tests |
| `MemberViewModel.kt` | Builds the state from upstream's client, the firewall and trusted networks, and carries out the actions |
| `MemberApp.kt` | What needs the activity: VPN consent, permissions, file pickers, the back key and the fonts |
| `ConnectionLog.kt` | The connection changes and their reasons, kept on the device |

The fonts (Outfit, Inter and JetBrains Mono, SIL Open Font License, text in `assets/fonts-OFL.txt`) are subsets with Latin letters; other scripts fall back to the system's font.

`scripts/test-android-firewall.sh` walks through the screens on an emulator in CI and keeps screenshots.
