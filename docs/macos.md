# ZTNET on macOS

One disk image brings the member's window and menu bar item, trusted networks, backups and the `ztnet` command. ZTNET has no firewall on macOS. Why it works this way: [ADR-010](adr/010-macos-app.md). It needs macOS 15 or later on Apple silicon; Intel is [switched off for now](#working-on-it).

## Install

1. Install the official [Tailscale app](https://tailscale.com/download/mac). ZTNET works through it.
2. Open the ZTNET disk image and drag ZTNET to Applications.
3. Open ZTNET. macOS refuses the first time, because the app comes without an Apple developer account. Choose Open Anyway in System Settings, Privacy & Security, or run the command below, and open it again.
4. Join a network. Choose Allow when macOS asks about devices on the local network: ZTNET checks the router with it ([trusted networks](#trusted-networks)).

```sh
xattr -dr com.apple.quarantine /Applications/ZTNET.app
```

The command takes the mark of a download off the app, so only use it on a disk image from this repository.

To update, quit ZTNET and drag the newer one over it. To uninstall, turn Start On Login off, quit ZTNET and delete it from Applications. Its data stays in the folders [below](#how-it-works).

## What Differs From Linux

The pages are those of the [desktop app](desktop.md), without Firewall.

| On Linux | On macOS |
| --- | --- |
| The per-app firewall | None. The app hides its pages and `ztnet firewall` is refused |
| The system tray | The menu bar. The window also comes back with a click on ZTNET in the Dock |
| Trusted networks work without the app | They work while ZTNET is open, also with its window closed. Start On Login opens it by itself |
| A trusted network has a Wi-Fi name | The router check alone tells networks apart |
| Members are in the `ztnet` group | Tailscale decides: administrators of the Mac may change the network |
| Ctrl in shortcuts | ⌘ |

## Commands

`/Applications/ZTNET.app/Contents/MacOS/ztnet` has these commands of the Linux one, without `sudo`:

| Command | Guide |
| --- | --- |
| `ztnet trusted ...` | [trusted-networks.md](trusted-networks.md#linux) |
| `ztnet up`, `ztnet down` | The on/off switch |
| `ztnet backup`, `ztnet restore` | [backup.md](backup.md#linux) |

## Trusted Networks

ZTNET recognizes a network by the key of its router's HTTPS page, so that page has to be on. If the router does not answer, look at ZTNET under Local Network in System Settings, Privacy & Security. macOS may ask again after an update.

## How It Works

Nothing runs as root and nothing is installed outside the app. The window runs `ztnet desktop` for each request and keeps one `ztnet watch` running, which pauses and resumes the network when macOS reports a change of addresses. It ends with the app.

| What | Where |
| --- | --- |
| Trusted networks, connection changes | `~/Library/Application Support/ZTNET`, for the member only |
| The log of `ztnet watch`: its own errors, never traffic ([ADR-004](adr/004-no-traffic-logs.md)) | `~/Library/Logs/ZTNET.log` |
| Tailscale | The local API of the app from Tailscale's site, of the one from the App Store, or of `tailscaled` alone |

## Limits

- ZTNET reaches the Tailscale app through the port that the app leaves in a file. If the app has ended, another account on the Mac can listen on that port and receive what ZTNET sends, the invite token of a join included. Tailscale's own command does the same. Join a network only while the Tailscale app runs, and on a Mac whose other accounts you trust.

## Working on It

| Path | What it is |
| --- | --- |
| `apps/dmg/` | The disk image: Tauri's settings, the app's icon and the menu bar's |
| `apps/dca/` | The window, shared with Linux and Windows |
| `apps/firewall/src/macos/` | The `ztnet` command |

On a Mac with Rust, Node.js and pnpm:

| Command | Does |
| --- | --- |
| `bash scripts/macos-dmg.sh` | Builds the disk image for Apple silicon; with `universal` for Intel too |
| `bash scripts/test-macos.sh <dmg> <folder> [folder]` | Installs it and checks it with real connections, with `headscale` and `tailscaled` from the first folder and a screenshot in the second. It changes the Mac, so only on a throwaway one |

CI's macOS job runs both and keeps the disk image and a screenshot. It is off until shortly before the release: with the repository variable `ENABLE_DMG` set to `true`, it builds for both processors and runs on Apple silicon with macOS 15, the oldest one ZTNET supports, and on an Intel Mac.

Not covered yet, for the owner on a real Mac: opening a downloaded copy, the local network question, the official Tailscale app from the site and from the App Store, a hosted Tailscale sign-in in the browser, moving between Wi-Fi networks, sleep, the menu bar, Start On Login, an exit node, and an Intel Mac.
