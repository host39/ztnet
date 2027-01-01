# The Android App

The member's screens on Android (#9, #10) follow the design in [#17](https://github.com/host39/ztnet/issues/17). Under them runs the official Tailscale client ([ADR-001](adr/001-upstream-and-headscale-compatibility.md)); what differs from upstream is in the [README](../README.md#our-custom-changes).

## Android Variants

| Variant | VPN and optional components |
| --- | --- |
| ZTNET | Network client and upstream split tunnelling |
| ZTNET With Headquarter | Network client and upstream split tunnelling, with an optional experimental build that embeds the Headquarter reporting agent |
| ZTNET Full | The network client and Palladium firewall in one VPN service, with the same optional Headquarter agent |

The variants use the same application ID and comparable version codes. An
update signed with the same key keeps the existing account, network and
trusted-network settings. Full can read its existing rules after switching
back from a network-only variant. Without the agent, Plain and Headquarter
support Android 8 and later, and Full requires Android 10. These builds
retain 32-bit x86 support. Headquarter and Full builds with the agent
require Android 12 or later and support arm64-v8a, armeabi-v7a and x86_64.
Plain always omits the agent.

## Build With Headquarter

Set `HEADQUARTER_ANDROID_SOURCE` to the absolute path of a clean
[Headquarter](https://github.com/host39/headquarter) checkout at the
revision in [headquarter.pin](../apps/apk/headquarter.pin). Setting this
variable enables the agent in Headquarter and Full. Use Android
SDK platforms 36 and 37.0, NDK 23.1.7779620, Rust with Clippy and the
[usual APK build tools](firewall-android.md#build-and-verify). From
`apps/apk` on Linux, build the shared library for all three ABIs before
assembling the APK.

```bash
export ANDROID_NDK_ROOT="$ANDROID_HOME/ndk/23.1.7779620"
(
  cd "$HEADQUARTER_ANDROID_SOURCE"
  for target in aarch64-linux-android armv7-linux-androideabi x86_64-linux-android; do
    rustup target add "$target"
    bash scripts/agent-android.sh "$target"
  done
)
TOOLCHAINDIR="$(go env GOROOT)" make ztnet-variant-debug ZTNET_VARIANT=headquarter
```

For Full, also set [`PALLADIUM_ANDROID_SOURCE`](firewall-android.md#build-and-verify)
and use `ZTNET_VARIANT=full` in the last command. Unset
`HEADQUARTER_ANDROID_SOURCE` to build either variant without the agent.

Only the agent module is embedded. The standalone app and its portal
remain separate. Enrollment is optional. The agent schedules its own
network-constrained job, independent of the VPN. The hub must still be
reachable when the tunnel is off. Enrollment stays in the app's local
storage and is excluded from ZTNET backups. Disconnecting discards the
local enrollment and stops reports. The device record stays on the hub.

## What Each Screen Does

| Screen | What it does |
| --- | --- |
| Join A Network | Server type, server address, invite token and device name, with a warning for an `http://` address; or a sign-in in the browser; or Use Only The Firewall in Full |
| Waiting For Approval | Shown until the administrator approves the device; it then connects by itself |
| Home | The on/off switch, Pause At Home once a network is trusted, with the reason for the current state, the device's own address, exit node, trusted networks, local network access, DNS and a firewall summary. No other device is shown |
| Exit Node | None, or an exit node the administrator allows, with its latency |
| Trusted Networks | The networks where ZTNET pauses, or only turns the exit node off ([trusted-networks.md](trusted-networks.md)) |
| Firewall | Full opens Palladium’s Firewall, App Rule, Activity and Search screens. The controls use the same ZTNET VPN service ([firewall-android.md](firewall-android.md)) |
| Connection Activity | The latest 100 ZTNET connection changes. Full keeps Palladium’s blocked attempts in its Firewall tab |
| Search | ZTNET pages and settings. Full searches apps and destinations in Palladium’s Firewall tab |
| Settings | DNS, theme and accent, Hide Hints, Back Up and Restore ([backup.md](backup.md)), device name, and leaving the network. More Settings opens upstream’s settings |

With ZTNET off, a firewall with rules keeps running: only the tunnel stops. Turning ZTNET off from the Quick Settings tile or the notification stops both, and the Firewall screen then says so.

## What Other Apps Can Switch

Any app on the phone, such as an automation tool, can send these intents. None of them turns the firewall off.

| Intent | Effect |
| --- | --- |
| `com.tailscale.ipn.CONNECT_VPN` | Turns ZTNET on, also when you turned it off |
| `com.tailscale.ipn.DISCONNECT_VPN` | Turns ZTNET off. While the firewall is on, only the tunnel stops and the rules keep holding. The Disconnect shortcut of the app's icon does the same |
| `com.tailscale.ipn.USE_EXIT_NODE` | Changes the exit node, or turns it off |

Where the design and the app differ:

- Rules and attempts stay on the device. Plain and Headquarter use upstream split tunnelling, so apps excluded from the VPN also leave the private network.
- Activity has no Allowed filter ([ADR-004](adr/004-no-traffic-logs.md)).
- The exit-node picker shows a disabled Proton choice while hints are visible. Direct Proton support in Full is tracked in [#138](https://github.com/host39/ztnet/issues/138).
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

`scripts/test-android-variants.sh` checks updates between variants on Android 12.
`scripts/test-android-headquarter.sh` uses the embedded agent's ADB control
provider and Headquarter's TLS test hub in both agent-enabled APKs. It checks
enrollment, limited reporting with the VPN off, a persisted job after reboot
and local disconnect. Full also reports with its firewall running and keeps
it running after disconnect. `scripts/test-android-firewall.sh` exercises Full
without the agent on Android 10 and keeps screenshots.
