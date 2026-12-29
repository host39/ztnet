# The Desktop App

The member's window and system tray menu on Linux (#12), Windows (#34) and macOS, after the design in [#17](https://github.com/host39/ztnet/issues/17). It is a small Tauri app around a web page. On Linux it comes in a package of its own, `ztnet-desktop`, which depends on the `ztnet` package ([linux.md](linux.md)). A server or Raspberry Pi installs only `ztnet`. This page describes Linux; [windows.md](windows.md) has the installer and what differs on Windows, and [macos.md](macos.md) the same for macOS.

## What Each Page Does

| Page | What it does |
| --- | --- |
| Join A Network | Server type, server address, invite token and device name; or a sign-in in the browser. The firewall works without any network |
| Home | The on/off switch, Pause At Home once a network is trusted, with the reason for the current state, the device's own address, exit node, trusted networks and a firewall summary. No other device is shown |
| Exit Node | None, or an exit node the administrator allows, with its latency |
| Trusted Networks | The networks where ZTNET pauses, or only turns the exit node off ([trusted-networks.md](trusted-networks.md)) |
| Firewall in Settings | Connects to an installed Palladium service for application rules, sites and Skip Exit Node ([firewall.md](https://github.com/atb00ker/palladium/blob/main/docs/firewall.md)); [user and system apps](#user-and-system-apps) and [programs by path](#programs-by-path) |
| Activity | Recent ZTNET connection changes. The Firewall area in Settings shows Palladium’s blocked events ([ADR-004](adr/004-no-traffic-logs.md)) |
| Settings | Local network access, DNS, theme and accent, start on login, tray icon, optional Headquarter and Palladium integrations, Hide Optional Integration Hints, Back Up and Restore ([backup.md](backup.md)), device name, leaving the network |
| Search | Pages, apps, sites and settings; for an app also why it is blocked, answered from the device's own rules and attempts |

The tray menu has the on/off switch, Pause At Home, the device's address, the exit nodes, and shortcuts to Trusted Networks and Settings. Palladium rules and blocked activity are in Settings. Closing the window keeps the app in the tray; without a tray icon it ends the app. The network and the firewall run without the app either way.

| Shortcut | Does |
| --- | --- |
| `Ctrl+K` | Search |
| `Ctrl+Shift+C` | The on/off switch |
| `Ctrl+,` | Settings |
| `G`, then a letter | Goes to a page |
| `?` | Lists the shortcuts |

### User And System Apps

The Firewall page lists the member's own apps first and filters by User Apps, System Apps or both. System apps came with the computer: packages Debian counts as its base, packages the desktop's own package (`ubuntu-desktop`, `task-gnome-desktop`) asks for, packages `apt` added for another one, and the snaps of the system image. Everything else is a user app: packages installed by name, Flatpaks, other snaps, and menu entries in the member's home or `/usr/local`. Nothing on Debian or Ubuntu records who chose a package, so an app that is part of an application suite's package, such as LibreOffice's, counts as a system app.

### Programs By Path

Add App takes any program, also one without a menu entry: type its path (`~/Apps/Paint.AppImage`) or its command (`curl`), or choose the file. The app follows links to the real file, which is what the firewall compares, and refuses scripts and snaps with the reason. The program stays in the list, allowed at first, until Remove Program. A program started from a terminal shares the terminal's rule; Copy Command gives the `ztnet firewall run` line that starts it with its own.

Where the design and the app differ:

- Search has no Ask AI, because no model runs on the device and rules and attempts are not sent anywhere.
- Activity has no Allowed filter ([ADR-004](adr/004-no-traffic-logs.md)).
- Home has one layout, without Customize Home, and no tile with traffic numbers, which would need traffic counters.
- Offering this device as an exit node and other routes stay with the administrator and the `tailscale` command.
- There is no Check For Updates: the package manager updates the app, and the app connects to nothing but its own computer's services.

## How It Works

The app runs with the member’s normal permissions. ZTNET owns the network socket and Palladium owns the optional firewall socket.

| Socket | Behind it |
| --- | --- |
| `/run/palladium/firewall.sock` | The optional Palladium firewall service |
| `/run/ztnet-desktop.sock` | systemd starts one `ztnet-device desktop` for each connection. It asks tailscaled's local API, and runs the `ztnet` command for the switch and trusted networks, so the window and the command line decide the same way |

The `ztnet` group can manage the network. The `palladium` group can manage firewall rules and read firewall Activity. Sign out and back in after joining either group to refresh the session permissions. A member’s desktop backup includes the firewall section only when that session can access Palladium.

A request is one line of JSON, an answer too: `{"ok":true,"result":...}` or `{"ok":false,"error":"..."}`.

| Request | Does |
| --- | --- |
| `{"op":"state"}` | The device's own network state, the exit nodes, trusted networks and connection changes. Other devices are left out |
| `{"op":"connect","on":true}` | The on/off switch, as `ztnet up` and `ztnet down` |
| `{"op":"join","server":"","token":"","device":""}` | Joins a network; without a token the state then holds the address to sign in at |
| `{"op":"sign_out"}` | Leaves the network |
| `{"op":"exit","id":""}` | Uses an exit node, or none |
| `{"op":"local_access","on":true}`, `{"op":"dns","on":true}` | Local network access with an exit node, the network's DNS |
| `{"op":"rename","device":""}` | The device's name |
| `{"op":"ping","address":""}` | An exit node's latency |
| `{"op":"here"}`, `{"op":"trust","name":"","any":false}`, `{"op":"distrust","name":""}`, `{"op":"pause_on_trusted","on":true}`, `{"op":"at_home","exit_only":false}` | Trusted networks |
| `{"op":"backup"}`, `{"op":"preview","backup":""}`, `{"op":"restore","backup":""}` | Backup, what a restore would change, and the restore |

The page reaches none of this directly. It calls the few commands of the shell (`apps/dca/shell/src/main.rs`), its content policy allows no address outside the app, and the shell opens nothing but the server's sign-in page.

## Install

```sh
sudo apt install ./ztnet_<version>_<arch>.deb ./ztnet-desktop_<version>_<arch>.deb
```

Installing `ztnet` adds the person who ran `sudo` to the `ztnet` group; sign out and in again once for it to apply. GNOME shows tray icons only with an AppIndicator extension, which Ubuntu has turned on.

## Working on It

| Path in `apps/dca/` | What it is |
| --- | --- |
| `src/` | The page: React, one stylesheet, no component library. `model.ts` holds the rules the pages share and has tests |
| `shell/` | The Tauri app, a Cargo workspace of its own because it needs WebKitGTK |

Building needs Node.js, pnpm and `libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev`.

| Command in `apps/dca/` | Does |
| --- | --- |
| `pnpm install`, `pnpm dev` | Runs the app against this computer's services |
| `pnpm check`, `pnpm test` | Biome, TypeScript and the page's tests |
| `pnpm bundle` | Builds the `.deb` |

`make desktop` runs every check. `ZTNET_DESKTOP_SOCKET` and `ZTNET_FIREWALL_SOCKET` point the app at other sockets for tests. The fonts are the Android app's, under the SIL Open Font License (`src/assets/fonts-OFL.txt`).

## Checks

| Check | Covers |
| --- | --- |
| `make desktop` | The page's rules, types and format; the shell's Clippy and tests |
| `scripts/test-desktop.sh <ztnet-desktop.deb>` (CI) | The package's name and dependency, and the app on a virtual screen with stand-in services: the window, the switch, the tray |
| `sudo scripts/test-policy.sh` (CI) | The network service against a real tailscaled and Headscale: joining, exit nodes, the switch, signing out |
| `sudo scripts/test-backup.sh` (CI) | Backup, preview and restore through the network service |
| `scripts/test-linux-package.sh` (CI) | The `ztnet` package brings the socket |

Not covered yet, for the owner on a real desktop: the tray in GNOME and KDE, apps started by the desktop, start on login, and a hosted Tailscale sign-in in the browser.
