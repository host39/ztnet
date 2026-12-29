<!-- markdownlint-disable MD033 MD041 -->

<div align="center">

<img src="docs/brand/logo/svg/ztnet-icon.svg" width="88" height="88" alt="" />

# ZTNET

[![Code quality](https://github.com/host39/ztnet/actions/workflows/code-quality.yml/badge.svg?branch=main)](https://github.com/host39/ztnet/actions/workflows/code-quality.yml)
[![Upstream](https://img.shields.io/badge/upstream-Tailscale-B4532A)](https://github.com/tailscale/tailscale-android)
[![Brand](https://img.shields.io/badge/brand-kit-9A4320)](docs/brand/README.md)

</div>

<!-- markdownlint-enable MD033 -->

ZTNET is a simple private network for a homelab, built as a thin layer over the official Tailscale clients. It works with hosted Tailscale and with a self-hosted Headscale server. We keep in sync with every upstream stable release and add only small changes of our own on top. Why and how: [ADR-001](docs/adr/001-upstream-and-headscale-compatibility.md).

ZTNET can work with Palladium, Headquarter and Proton Pack. [ADR-011](docs/adr/011-core-and-optional-agents.md) describes the integrations and platform migration. The paths below describe the current checkout.

## Repository Layout

| Path | What it is |
| --- | --- |
| `apps/apk/` | The official Tailscale Android app, plus our custom changes. A vendored copy, synced by the script below. |
| `apps/linux/` | The `ztnet` Linux package: one setup step for the network and, optionally, the Headquarter agent ([docs/linux.md](docs/linux.md)), plus the desktop app’s network socket. Install Palladium separately for a firewall. |
| `apps/dca/` | `ztnet-desktop`, the window and system tray menu for the desktop ([docs/desktop.md](docs/desktop.md)). |
| `apps/exe/` | The Windows installer: that window with the per-app firewall as a Windows service ([docs/windows.md](docs/windows.md)). |
| `apps/dmg/` | The macOS disk image: that window with the `ztnet` command, without a firewall ([docs/macos.md](docs/macos.md)). |
| `packages/windows/` | The calls into Windows that the service and the window need. |
| `apps/openwrt/` | The `ztnet` OpenWrt package: upstream tailscaled slimmed with upstream's build tags, the `ztnet` command, the procd service and UCI config ([docs/openwrt.md](docs/openwrt.md)). |
| `apps/exit/` | A lab exit node that leaves through ProtonVPN: Quadlet files for Podman and a Compose file for Docker around proton-pack and the official Tailscale container ([docs/exit-proton.md](docs/exit-proton.md)). |
| `spec/trusted/`, `apps/apk/libtailscale/trusted/` | Pause on trusted networks: the decision test vectors Linux and Android share, and the Android side's decision in Go ([docs/trusted-networks.md](docs/trusted-networks.md)). |
| `spec/backup/`, `apps/apk/libtailscale/backup/` | Backup and restore on the device: the file format cases Linux and Android share, and the Android side in Go ([docs/backup.md](docs/backup.md)); the Linux side is in `apps/device/`. |
| `apps/device/` | The desktop network tools for Linux, Windows and macOS, including backup. Windows retains its firewall service until its separate migration. |
| `spec/firewall/` | The firewall test vectors Linux, Windows and Android share. |
| `spec/policy/` | The reference access policy for hosted Tailscale and Headscale, with its own tests ([docs/access.md](docs/access.md)). |
| `apps/apk/libtailscale/firewall/`, `apps/apk/libtailscale/ztnet_firewall.go`, `apps/apk/android/src/main/java/io/github/host39/ztnet/` | The per-app firewall on Android, in the VPN service ([docs/firewall-android.md](docs/firewall-android.md)). New files of ours inside the upstream tree. |
| `apps/mcp/` | `ztnet-mcp`, the read-only MCP server for administrators ([docs/mcp.md](docs/mcp.md)). ZTNET's own Rust, in the root Cargo workspace. |
| `scripts/sync-upstream.sh` | Applies a newer upstream release to `apps/apk/` as one linear commit. |
| `scripts/upstream.env` | The upstream commit `apps/apk/` is based on. |
| `docs/adr/` | Architecture decisions. |
| `docs/dev.md` | Checks, upstream sync and Git hooks for working on the repository. |
| `docs/brand/` | The ZTNET brand kit: logo, icons, social images and colours. |
| `docs/template.md` | Which shared template conventions apply here. |
| `hooks/`, `scripts/delete-merged-branch` | Push guard and safe local branch cleanup. |
| `docs/IDEA.md`, `docs/ARCHITECTURE.md` | What ZTNET should be and how it is built. |
| `docs/product/` | The first requirements and how each one maps to an issue. |
| `README.md` | This file. The source of truth for what we have changed and why. |

## Current Upstream Version

`scripts/upstream.env` records the upstream branch and commit. Today that is `release-branch/1.106` at `bf0e20f`, with `tailscale.com v1.106.8`. Run `scripts/sync-upstream.sh` for each new stable patch release, within a week, or the same day for a security bulletin that affects a feature we ship.

## Our Custom Changes

List every change to an upstream file here with its reason, and confirm each one after a sync.

### ZTNET Identity (#4)

ZTNET builds install and show as ZTNET, so they sit beside the official Tailscale app on one device and are not mistaken for it. Only the identity a person sees changed; everything upstream's code, tools or servers key on stays as it is.

| File under `apps/apk/` | Change | Reason |
| --- | --- | --- |
| `android/build.gradle.kts` | `applicationId = "io.github.host39.ztnet"` | A ZTNET build gets its own install identity instead of `com.tailscale.ipn`. The Gradle `namespace`, the Kotlin and Java package `com.tailscale.ipn` and the generated `R` and `BuildConfig` classes stay upstream's, so no source file moves. |
| `android/src/main/res/xml/shortcuts.xml` | `targetPackage` is the new application ID | Static shortcuts name the installed package; the target classes stay `com.tailscale.ipn.*`. |
| `android/src/main/AndroidManifest.xml` | Application label uses `@string/app_name` | Upstream hard codes "Tailscale" there. |
| `android/src/main/res/values/strings.xml` | App name, Quick Settings tile, About screen, welcome title and connection failure notification say ZTNET; the About footnote adds "ZTNET is built on the Tailscale Android app" | Strings that name the app itself. Strings that describe the Tailscale network or client (Tailscale DNS, Tailscale addresses, the admin console) stay, because ZTNET runs that client against hosted Tailscale or Headscale. |
| `Makefile` (`run` target), `scripts/deeplink-probe.go`, `integration/androidvmtest/*_test.go` | Start the app by application ID plus the full class name | `am start -n pkg/.Class` resolves the class against the application ID, which no longer matches the class package. |

Kept on purpose, because changing them would break compatibility or grow the patch for no gain:

- Intent actions such as `com.tailscale.ipn.CONNECT_VPN` and `com.tailscale.ipn.USE_EXIT_NODE`. Automation tools send them to the app by name, and they are plain strings, not package names.
- The `tailscale://navigate` deep link, which only the app's own screens and tests use.
- Managed configuration (MDM) keys in `app_restrictions.xml`, which follow Tailscale's documented names.
- The Go module path `github.com/tailscale/tailscale-android`, `libtailscale`, the version from `tailscale.version`, and what the client reports to the control server, which hosted Tailscale and Headscale read.
- Licenses, copyright lines and the branding policy.

### ZTNET Android Variants (#132)

Plain, Headquarter and Full use the same install identity and version-code scheme. The Plain
and Headquarter build targets use a network-only library and expose the upstream split-tunnelling
behavior. The separate Headquarter integration is tracked in [#133](https://github.com/host39/ztnet/issues/133).
The existing release and debug Make targets produce Full.

| File under `apps/apk/` | Change | Reason |
| --- | --- | --- |
| `android/build.gradle.kts` | Adds three flavors and chooses their native AARs | Plain and Headquarter exclude the firewall engine and screens |
| `Makefile` | Builds the two native AARs separately and selects Full for the existing artifact aliases | Existing build and signing commands still produce the complete APK |

### Member Screens (#9, #10, #52)

ZTNET's own screens replace upstream's main screen and its introduction ([docs/android.md](docs/android.md)). They are new files in `apps/apk/android/src/main/java/io/github/host39/ztnet/`: the screens in `ui/`, `MemberViewModel.kt` and `MemberApp.kt` that connect them to the client, and `ConnectionLog.kt`. Upstream's other screens stay and open from Settings, More Settings.

| File under `apps/apk/` | Change | Reason |
| --- | --- | --- |
| `android/src/main/java/com/tailscale/ipn/MainActivity.kt` | The main route shows `MemberApp` instead of `MainView`, and upstream's introduction never opens | The member UI design (#17) |
| `android/src/main/java/com/tailscale/ipn/ui/model/Ipn.kt` | `Prefs.HostName` is read and written as `Hostname`, the name Go uses | Signing in sends the preferences back, which dropped the device name chosen on the Join screen |
| `android/src/main/java/com/tailscale/ipn/StopVPNWorker.java`, `AutomationActivity.kt`, `App.kt` | `DISCONNECT_VPN` stops only the tunnel while the firewall is on, and the notification's Disconnect goes to the service instead of sending that intent | Another app with a rule could turn the firewall off with one message |
| `android/src/main/java/com/tailscale/ipn/IPNService.kt` | A start action for the firewall alone, a restart after Android killed the service also when only the firewall ran, a start that reaches a closed instance lets it close again, and while the firewall is on a change of the split tunnelling list is applied without a restart of the VPN | The firewall works without a network to connect to |
| `android/src/main/res/drawable/ic_launcher_foreground.xml`, `ic_tile.xml`, `ic_notification.xml`, `ic_notification_disabled.xml`, `drawable-xhdpi/tv_banner.png`, `values/ic_launcher_background.xml` | The ZTNET mark and colour | The launcher, splash screen, Quick Settings tile, notifications and TV banner showed the Tailscale logo; from the [brand kit](docs/brand/README.md) |
| `android/src/main/res/mipmap-*dpi/ic_launcher*.webp` | Removed | Android 8 and later, the oldest the app runs on, use the vector icon |

### Firewall on Android (#33)

The per-app firewall runs inside the inherited VPN service ([ADR-003](docs/adr/003-firewall-enforcement.md), [docs/firewall-android.md](docs/firewall-android.md)). Its code is in new files (`apps/apk/libtailscale/firewall/`, `apps/apk/libtailscale/ztnet_firewall.go`, `apps/apk/android/src/main/java/io/github/host39/ztnet/`); upstream files get only the hooks into them, each marked with a `ZTNET` comment.

For [#132](https://github.com/host39/ztnet/issues/132), the Go target also supports a
network-only build using the `ztnet_nofirewall` tag. The tag selects pass-through
VPN hooks and keeps firewall rules out of restore operations. CI checks the Android
build and its Go dependency graph in both configurations.

| File under `apps/apk/` | Change | Reason |
| --- | --- | --- |
| `libtailscale/net.go` | `updateTUN` adds the default routes while the firewall is on, wraps the new TUN device in the filter, and starts firewall-only mode, before it closes the old VPN, when Tailscale has no tunnel; `CloseTUNs` also closes firewall-only mode. VPN activation is reported after registering the TUN device | Every app's traffic has to pass the filter, and the firewall works without a tailnet |
| `libtailscale/backend.go` | The backend loop starts firewall-only mode when the VPN service arrives without a tunnel, or arrives again with no VPN open, and rebuilds the VPN when the firewall turns on or off; a failed build is tried again, a VPN with the tunnel that cannot be built leaves the firewall alone running, and a network change updates the filter | The same life cycle as Tailscale's own tunnel |
| `go.mod` | `golang.org/x/net` and `gvisor.dev/gvisor` move from indirect to direct requirements, at the versions Tailscale already uses | The filter parses DNS answers and runs the forwarder's network stack |
| `android/src/main/java/com/tailscale/ipn/IPNService.kt` | Loads the firewall in `onCreate`, keeps the service for the Always-on and lockdown status, and while the firewall is on keeps only ZTNET out of the VPN. Reports when Android revokes VPN access | Apps outside the VPN would be outside the firewall; the split tunnelling list means Skip Exit Node instead |
| `android/src/full/AndroidManifest.xml` | Declares the firewall's control provider, guarded by the `DUMP` permission | A control path for tests and support in Full |

### LAN Access Through an Exit Node (#6)

ZTNET keeps the local network reachable while an exit node is in use; upstream turns it off by default ([ADR-006](docs/adr/006-connectivity-access-dns-exit.md), [docs/access.md](docs/access.md)). Each change is marked with a `ZTNET` comment.

| File under `apps/apk/` | Change | Reason |
| --- | --- | --- |
| `android/src/main/java/com/tailscale/ipn/ui/dataSource/LoginActionsDataSource.kt` | `login()` sets `ExitNodeAllowLANAccess = true` in the sign-in preferences | Every sign-in path (browser, auth key, custom server) goes through it |
| `android/src/main/java/com/tailscale/ipn/IntegrationLoginWorker.kt` | The managed sign-in sets `ExitNodeAllowLANAccess = true` | The one sign-in path outside `login()` |
| `android/src/main/java/com/tailscale/ipn/IPNReceiver.java` | The `USE_EXIT_NODE` intent's `allowLanAccess` defaults to `true` | An automation that selects an exit without the extra would otherwise turn LAN access off |

### Trusted Networks (#13)

On a trusted network the app pauses the tunnel, or only turns the exit node off, and undoes it on leaving ([ADR-008](docs/adr/008-pause-on-trusted-networks.md), [docs/trusted-networks.md](docs/trusted-networks.md)). The code is in new files (`apps/apk/libtailscale/trusted/`, `apps/apk/libtailscale/ztnet_trusted.go`, `TrustedNetworks.kt` beside the firewall's); upstream files get only these hooks, each marked with a `ZTNET` comment.

| File under `apps/apk/` | Change | Reason |
| --- | --- | --- |
| `android/src/main/java/com/tailscale/ipn/NetworkChangeCallback.kt` | Tells `TrustedNetworks` when the default network changes | Arriving and leaving are default network changes |
| `android/src/main/java/com/tailscale/ipn/IPNService.kt` | Reports start and stop requests to `TrustedNetworks`, except its own pause. Always-on VPN and a restart leave the tunnel off when the member turned it off or it is paused. The start after a pause has an action of its own that does not count as the member's and starts nothing that was turned off meanwhile (`App.kt` sends it, `StartVPNWorker.java` picks it) | Only the member turns ZTNET on; a stop from the member stays a stop after leaving; a start at home waits there while Pause At Home is on |
| `android/src/main/java/com/tailscale/ipn/QuickToggleService.java` | The tile stays on while paused at home, and a tap then turns ZTNET off | The tile is the on/off switch, which a pause leaves on |
| `android/src/main/AndroidManifest.xml` | Declares `TrustedNetworkReceiver` (not exported), and `ACCESS_FINE_LOCATION` and `ACCESS_BACKGROUND_LOCATION` | Android wakes the app with it while paused; Android gives the Wi-Fi name only with location, also in the background |
| `android/src/main/java/io/github/host39/ztnet/FirewallProvider.kt` | `trusted`, `set-trusted`, `trusted-here` and `trusted-pin` methods | The same control path for tests and support |

### Backup and Restore (#52)

Only new files: `apps/apk/libtailscale/backup/` and `apps/apk/libtailscale/ztnet_backup.go`, used by Settings and `FirewallProvider.kt` ([docs/backup.md](docs/backup.md)).

## License

[PolyForm Noncommercial License 1.0.0](./LICENSE). Noncommercial use, changes, and redistribution are allowed as long as the license terms and the `Required Notice` line travel with the code. Commercial use needs a separate license from the copyright holder.

This covers ZTNET's own code, including the files under `apps/apk/` whose header says so. The Tailscale Android app in `apps/apk/`, with our small changes to its files, stays under Tailscale's [BSD 3-Clause license](apps/apk/LICENSE), and the fonts stay under the [SIL Open Font License](apps/dca/src/assets/fonts-OFL.txt).

See [BRANDING.md](BRANDING.md) for logo and icon reuse, including in forks.
