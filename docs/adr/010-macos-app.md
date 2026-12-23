# ADR-010: The macOS App

## Status

Accepted. The owner approved macOS on 2026-12-23, without a developer account, without signing and without a firewall. The defaults listed at the end may still be changed by the owner. How it is used: [docs/macos.md](../macos.md).

## Context

The member's window exists for Linux and Windows as one Tauri app ([desktop.md](../desktop.md)). There it talks to a local service, which the firewall needs. Apple's content filter needs a paid account, so macOS has no firewall (#35 is closed as not planned), and what is left is the network: joining, the connect switch, exit nodes, trusted networks and backups.

## Decision

### No Service

Nothing runs as root. Without a firewall nothing has to hold while nobody is signed in, and Tailscale's local API answers the member directly. The disk image holds one app with two programs: the window, and `ztnet`, the same crate as the service on Linux and Windows. The window runs `ztnet desktop` for each request and keeps one `ztnet watch` for trusted networks ([ADR-008](008-pause-on-trusted-networks.md), with the shared test vectors). `ztnet` refuses root, whose files would lock the member out.

### The Network

The network itself is the official Tailscale app, installed by the member and never bundled. Its app from the site, its app from the App Store and `tailscaled` alone each offer the local API in another way, and `ztnet` tries them in the way Tailscale's own command does. Tailscale's own rules decide who may change something.

### Trusted Networks Without a Wi-Fi Name

macOS tells the Wi-Fi name only to apps that may know the location. ZTNET does not ask for that. The router check identifies a network without it, and the name alone never made a network trusted.

### The Package

One disk image (`apps/dmg/`) for Apple silicon. The build can add Intel, which the owner left off on 2026-12-23 until shortly before the release, to save CI time (`INTEL_MACS`, [macos.md](../macos.md#working-on-it)). The signature is ad hoc: it names nobody and needs no account, but Apple silicon runs no program without one. macOS therefore refuses a downloaded copy until the member allows it.

## Alternatives

| Alternative | Why not |
| --- | --- |
| A launch daemon, as the service on Windows | Runs as root and needs an installer, to do what the member may do anyway |
| A launch agent for trusted networks | One more thing to install and remove; Start On Login already starts the app |
| pf rules as a firewall | pf knows users and addresses, not apps |
| A `.pkg` installer | Only needed to put something outside the app |

## Consequences

- Trusted networks work only while the app is open, with or without its window.
- macOS ties the local network permission to the app's signature. An ad hoc one changes with each build, so macOS may ask again after an update.
- A download needs one extra step before it opens.

## Defaults the Owner May Change

- No Wi-Fi name, rather than asking for the location.
- macOS 15 as the oldest version.
