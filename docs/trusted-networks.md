# Trusted Networks

On a trusted home network that already reaches the lab, ZTNET pauses the tunnel and resumes it on leaving (#13). Or, with Exit Node Off, it keeps the tunnel and only turns the exit node off at home, so the exit node is used away from home only. Why it works this way: [ADR-008](adr/008-pause-on-trusted-networks.md). Android ([android.md](android.md)) and the Linux desktop app ([desktop.md](desktop.md)) have the screens, and Linux has the `ztnet` command.

## How a Network Is Trusted

A trusted network has a name, an optional Wi-Fi name and a router check: an HTTPS server on that network (the gateway's port 443 by default) and the pin of its TLS key, taken when the network is added. After each network change the device asks that server for its key over the network itself, never through the tunnel. A network that only copies the Wi-Fi name is not trusted. Mobile data never is.

The router needs to answer HTTPS: OpenWrt with LuCI over HTTPS does, and so does any other HTTPS server on the home network. After a new router or a new certificate key, add the network again.

## What Happens

| Situation | Pause (default) | Exit Node Off |
| --- | --- | --- |
| Arriving home with the tunnel on (and an exit node, for Exit Node Off) | The tunnel pauses | The exit node goes off; the lab stays reachable |
| Leaving for another network or mobile data | The tunnel resumes | The exit node comes back |
| Turning it on at home (the switch, or choosing an exit node) | Connect Anyway: it stays on at home until you leave | The same |
| Turning the switch off | It stays off, also after leaving | The switch is not about the exit node |
| Pause On Trusted Networks turned off while paused | Resumes | The exit node comes back |

The firewall ([firewall.md](firewall.md)) keeps working while paused. Nothing about traffic is recorded ([ADR-004](adr/004-no-traffic-logs.md)).

## Linux

The `ztnet` package installs a NetworkManager hook (`/usr/lib/NetworkManager/dispatcher.d/90-ztnet-trusted`) that runs `ztnet trusted check` after each connection change. Nothing runs in between.

| Command | Does |
| --- | --- |
| `ztnet trusted` | Shows the setting, the list and whether it is paused |
| `sudo ztnet trusted add <name> [--ssid <name> \| --any-ssid] [--check <host:port>]` | Trusts the current network: its Wi-Fi name (or any Wi-Fi name, for a wired network) and the router check, the gateway's port 443 unless `--check` |
| `ztnet trusted here` | The current network for the desktop app: Wi-Fi name, router check, its key and the trusted network it is, separated by tabs |
| `sudo ztnet trusted remove <name>` | Forgets a network |
| `sudo ztnet trusted on` / `off` | Pause On Trusted Networks on or off |
| `sudo ztnet trusted home pause` / `exit` | What happens at home: pause the tunnel, or only turn the exit node off |
| `sudo ztnet up` / `down` | The connect switch: `up` at home is Connect Anyway, `down` stays down |

The list, the state and the latest 100 connection changes (time, what happened, which network) live in `/var/lib/ztnet`. A plain `tailscale up` while paused is noticed at the next network change and counts as Connect Anyway. Machines without NetworkManager get no automatic pause.

## Windows

The same commands without `sudo`, run by ZTNET's service at each change of addresses ([windows.md](windows.md)).

## macOS

The same commands without `sudo` and without a Wi-Fi name. The ZTNET app checks at each change of addresses while it is open ([macos.md](macos.md#trusted-networks)).

## Android

The app notices network changes through upstream's network callback while it runs. While paused it may be stopped, so Android wakes it when a network becomes available, and a check every 15 minutes catches a move to mobile data that was already connected. Neither exists while not paused. It reads the Wi-Fi name with the location permission (Allow All The Time, because checks run in the background) and location turned on; without it, the router check decides alone. Add Trusted Network asks for location, and Trusted Networks offers Allow All The Time.

For tests and support, `adb shell content call` reaches the same control path as the firewall ([firewall-android.md](firewall-android.md)):

```sh
pkg=io.github.host39.ztnet
adb shell pm grant $pkg android.permission.ACCESS_FINE_LOCATION
adb shell pm grant $pkg android.permission.ACCESS_BACKGROUND_LOCATION
adb shell content call --uri content://$pkg.firewall --method trusted-here    # {"network","ssid","check"}
adb shell content call --uri content://$pkg.firewall --method trusted-pin --arg 192.168.1.1:443
adb shell "content call --uri content://$pkg.firewall --method set-trusted --arg '{\"enabled\":true,\"home\":\"pause\",\"networks\":[{\"name\":\"Home\",\"ssid\":\"Lab39\",\"check\":\"192.168.1.1:443\",\"pin\":\"sha256//...\"}]}'"
adb shell content call --uri content://$pkg.firewall --method trusted
```

`home` is `pause` or `exit`; it cannot change while paused.

## Checks

| Command | Does |
| --- | --- |
| `go test ./libtailscale/trusted` (in `apps/apk/`) | The shared decisions (`spec/trusted/vectors.json`), the router check match, the list and the saved state |
| `scripts/test-trusted.sh --vectors-only` (in `make test`) | The same decisions in the Linux `ztnet` command |
| `sudo scripts/test-trusted.sh` (CI) | The Linux flow with stand-ins for `tailscale`, `ip`, `nmcli` and the local API, and a local TLS server as the router: pause, resume, Connect Anyway, a `ztnet down` that stays down, a copied Wi-Fi name, the setting, Exit Node Off |

Not covered yet, for the owner on real devices: battery use while paused, home Wi-Fi to mobile data and back on a phone (Doze, a stopped app), a real router's HTTPS key, and a desktop with NetworkManager.
