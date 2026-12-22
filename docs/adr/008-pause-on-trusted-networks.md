# ADR-008: Pause on Trusted Networks

## Status

Proposed (#13). Built with the defaults below; the owner may change any of them. The screens (Trusted Networks, Paused At Home, the Add Trusted Network pop-up) follow the design in #17 and come with the clients (#9, #12).

## Context

The requirements ask that a phone or desktop on a trusted home network that already routes to the lab stops keeping a redundant tunnel, resumes it on leaving, and never turns a deliberate disconnect back on. Routers are out of scope. The design in #17 adds three rules: trusting a network needs a router check besides the Wi-Fi name, so a network that copies the name is not trusted; the paused state has a Connect Anyway button that keeps the tunnel on there until the member turns it off; and Pause On Trusted Networks is one setting that can be turned off.

The owner added on 2026-12-20: on Android, and on the desktop if possible, there should be an option to use the exit node only when not on the home network. That is the same trusted network list with a second answer to "what happens at home".

Upstream Tailscale has no such feature on Android or Linux. [ADR-001](001-upstream-and-headscale-compatibility.md) keeps ZTNET a thin layer over the official clients, so the pause has to use upstream's own switch (`WantRunning`) and add as little as possible.

## Decision

### One Decision, Two Platforms

The decision is a small state machine with two remembered values: `paused` (the trusted network the tunnel was paused on) and `anyway` (the trusted network the member chose Connect Anyway on). Events are a network change and the member's switch.

| Event | Result |
| --- | --- |
| Arriving on a trusted network with the tunnel running | Pause (`WantRunning` off), remember the network |
| Leaving for another network while paused | Resume (`WantRunning` on) |
| No network at all while paused | Wait |
| The tunnel was turned on while paused, or the member's switch turns it on on a trusted network | Connect Anyway on that network, until leaving it |
| The member's switch turns it off | Forget the pause: off stays off after leaving |
| Pause On Trusted Networks turned off while paused | Resume |

The cases are shared test vectors (`spec/trusted/vectors.json`). Android runs them in Go (`apps/apk/libtailscale/trusted`, called from Kotlin through gomobile, as the firewall is); Linux runs them in the `ztnet` command, checked against the same file.

### At Home: Pause or Exit Node Off

One setting, `home`, chooses what happens on a trusted network:

| `home` | At home | Elsewhere |
| --- | --- | --- |
| `pause` (default) | The tunnel pauses | The tunnel resumes |
| `exit` | The tunnel stays on, lab addresses keep working; the exit node goes off, so internet traffic leaves directly | The exit node comes back |

`exit` uses the same decision, with "running" meaning "the tunnel runs and uses an exit node". It turns the exit node off and on with upstream's own `set-use-exit-node-enabled` local API call, which remembers the exit node it turned off and brings back that one, the same call the app's exit node switch makes. Choosing an exit node at home is Connect Anyway. The connect switch is not about the exit node, so in this mode it changes nothing here. The mode cannot change while paused, so a paused tunnel is never left without a way back.

### The Router Check

A trusted network is a name, an optional Wi-Fi name and a router check: an HTTPS server on that network (the gateway's port 443 by default) and the SHA-256 pin of its TLS public key, in curl's `sha256//<base64>` form. The pin is taken when the member adds the network and shown in the pop-up. On every network change the device connects to that host and port over the underlying network (never through the tunnel) and compares the key. The certificate itself is not verified: self-signed router certificates are the normal case, and the pin is the check.

- A network that copies the Wi-Fi name, or answers on the gateway's address with another key, is not trusted.
- The Wi-Fi name narrows the match. Linux reads it from NetworkManager. Android gives it only with the location permission and location turned on, and in the background only with Allow All The Time, so ZTNET declares `ACCESS_FINE_LOCATION` and `ACCESS_BACKGROUND_LOCATION` (owner, 2026-12-20: asking for location to read the Wi-Fi name is fine). The screens (#12) ask for it when the member adds a trusted network; until then `adb shell pm grant` gives it. Without the permission the router check decides on its own.
- Mobile data is never trusted. A router check costs one TLS handshake, and only after a network change while the tunnel runs or is paused.
- The router needs HTTPS. OpenWrt with LuCI over HTTPS has it; any other HTTPS server on the home network works as the check too.

### Android

- **Pause:** with the firewall off, the same stop the member's switch sends, so the VPN service and its battery use stop. With the firewall on, only `WantRunning` goes off, so the service keeps firewall-only mode ([ADR-003](003-firewall-enforcement.md)).
- **Resume:** upstream's expedited `StartVPNWorker`, the same path the `CONNECT_VPN` intent uses, so it works from the background.
- **Noticing a change:** while the app runs, upstream's network callback reports default network changes. While paused, the app may be stopped, so a network request with a PendingIntent wakes it when a network becomes available, and a periodic check every 15 minutes (WorkManager, which also survives a reboot) catches a move to mobile data that was already up. Both exist only while paused. No polling otherwise.
- **The member's switch:** IPNService reports its start and stop requests, except ZTNET's own pause.
- **Exit node off:** upstream's `Client.setUseExitNode`, from the app's own scope.
- **Control path until the screens exist:** `trusted`, `set-trusted`, `trusted-here` and `trusted-pin` on the existing adb-only provider.

### Linux

- `ztnet trusted add|remove|on|off|list` keeps the list in `/var/lib/ztnet`; `ztnet up` and `ztnet down` are the member's switch.
- A NetworkManager dispatcher hook runs `ztnet trusted check` after each connection change, so nothing runs in between: no daemon, no timer. The pause is `tailscale down`, the resume `tailscale up`; the firewall helper is not touched.
- `ztnet trusted home exit` turns only the exit node off at home, through `tailscaled`'s local API socket with `curl` (root only, as the hook runs).
- A plain `tailscale up` while paused is seen at the next network change and counts as Connect Anyway. `ztnet down` is the switch that stays off after leaving.

### What Is Not Built

- Routers: excluded by the requirements.
- Battery measurement and real phone transitions (home Wi-Fi to mobile data, Doze) are checked with the owner on a real phone (#13 acceptance), not in CI.
- No logs: pausing records nothing about traffic ([ADR-004](004-no-traffic-logs.md)). Linux writes one journal line per pause or resume.

## Consequences

### Positive

- The same tested decision on both platforms; Connect Anyway and a manual disconnect behave as the design says.
- The exit node can be used only away from home, with the lab reachable everywhere.
- No daemon on Linux, wake-ups only while paused on Android.

### Negative

- The router check needs an HTTPS server on the home network, and re-adding the network after its key changes (a new router or certificate key).
- On Android, a move from home Wi-Fi to mobile data that was already connected may be noticed up to 15 minutes late while the app is stopped.
- Linux without NetworkManager (systemd-networkd only) gets no automatic pause; `ztnet trusted check` can be run by other means.

## Defaults Taken (Owner May Change)

- The router check must pass; a Wi-Fi name alone is never trusted (#17 open question).
- The default check is the gateway's port 443.
- Android asks for location to read the Wi-Fi name (owner confirmed), and still works without it.
- Pause On Trusted Networks is on by default; the list starts empty; at home the tunnel pauses (`home` is `pause`) until the member picks Exit Node Off.
- The periodic check while paused runs every 15 minutes, WorkManager's minimum.
