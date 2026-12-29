# Trusted Networks

ZTNET has two switches that do not touch each other:

- **On/off** is the member's. Only a person turns it, and nothing turns it on or off by itself. Off is off everywhere.
- **Pause At Home** says what a ZTNET that is on does on a trusted home network that already reaches the lab (#13). On, it pauses there and resumes on leaving. Off, it stays connected there too, which is how to force a connection at home.

While ZTNET is paused, its on/off switch stays on. With Exit Node Off chosen for home, Pause At Home keeps the tunnel and only turns the exit node off there, so the exit node is used away from home only. Why it works this way: [ADR-008](adr/008-pause-on-trusted-networks.md). Android ([android.md](android.md)) and the Linux desktop app ([desktop.md](desktop.md)) have the screens, and Linux has the `ztnet` command.

On Linux, the optional Palladium firewall and Headquarter agent run independently of Pause At Home. On Android Full, an enabled local firewall stays on while the private network tunnel pauses.

A Proton Pack device that advertises a Tailscale exit follows the same Exit Node Off setting as other exit nodes. If you turn the tunnel off at home, leaving restores the exit preference for the next time you connect. The tunnel stays off until you turn it on.

## How a Network Is Trusted

A trusted network has a name, an optional Wi-Fi name and a router check: an HTTPS server on that network (the gateway's port 443 by default) and the pin of its TLS key, taken when the network is added. After each network change the device asks that server for its key over the network itself, never through the tunnel: the connection is bound to the interface that leads to the internet outside every VPN, by a default route of either IP family or by routes that cover the internet together, so a tailnet or VPN route to the same address does not count. Two limits: an IPsec VPN that works by policies instead of an interface of its own (strongSwan or libreswan without XFRM interfaces) still catches the check, and a name in `--check` is looked up by the system's resolver, so give an address where the tailnet or an exit node sets the DNS server. A network that only copies the Wi-Fi name is not trusted. Mobile data never is.

On a computer the whole check ends after five seconds, and turning ZTNET off works while it waits. A pause is saved before the tunnel goes down and cleared after it is back, so a full disk leaves the tunnel up instead of leaving it off after you go. While paused, a network that has only IPv6 is given eight seconds for IPv4 to arrive before ZTNET resumes.

The router needs to answer HTTPS: OpenWrt with LuCI over HTTPS does, and so does any other HTTPS server on the home network. After a new router or a new certificate key, add the network again.

## What Happens

| Situation | Pause (default) | Exit Node Off |
| --- | --- | --- |
| Arriving home with the tunnel on (and an exit node, for Exit Node Off) | The tunnel pauses | The exit node goes off; the lab stays reachable |
| Leaving for another network or mobile data | The tunnel resumes | The exit node comes back |
| Turning ZTNET on at home, or choosing an exit node there | It is on and waits, paused, until you leave | The exit node waits until you leave |
| Turning ZTNET off | It stays off, also after leaving and when Pause At Home changes | The same; the exit node choice is kept |
| Turning Pause At Home off at home | Connects there, if ZTNET is on | The exit node comes back |
| Turning Pause At Home on at home | Pauses, if ZTNET is on | The exit node goes off |

The firewall ([firewall.md](https://github.com/atb00ker/palladium/blob/main/docs/firewall.md)) keeps working while paused. Nothing about traffic is recorded ([ADR-004](adr/004-no-traffic-logs.md)).

## Linux

The `ztnet` package installs a NetworkManager hook (`/usr/lib/NetworkManager/dispatcher.d/90-ztnet-trusted`) that runs `ztnet trusted check` after each connection change. Nothing runs in between.

| Command | Does |
| --- | --- |
| `ztnet trusted` | Shows the setting, the list and whether it is paused |
| `sudo ztnet trusted add <name> [--ssid <name> \| --any-ssid] [--check <host:port>]` | Trusts the current network: its Wi-Fi name (or any Wi-Fi name, for a wired network) and the router check, the gateway's port 443 unless `--check` |
| `ztnet trusted here` | The current network for the desktop app: Wi-Fi name, router check, its key and the trusted network it is, separated by tabs |
| `sudo ztnet trusted remove <name>` | Forgets a network |
| `sudo ztnet trusted on` / `off` | Pause At Home on or off |
| `sudo ztnet trusted home pause` / `exit` | What happens at home: pause the tunnel, or only turn the exit node off |
| `sudo ztnet up` / `down` | The on/off switch: `down` stays down, `up` at home waits there while Pause At Home is on |

The list, the state and the latest 100 connection changes (time, what happened, which network) live in `/var/lib/ztnet`. A plain `tailscale up` while paused is noticed at the next network change and paused again; `ztnet trusted off` is the way to connect at home. Machines without NetworkManager get no automatic pause.

## Windows

The same commands without `sudo`, run by ZTNET's service at each change of addresses ([windows.md](windows.md)).

## macOS

The same commands without `sudo` and without a Wi-Fi name. The ZTNET app checks at each change of addresses while it is open ([macos.md](macos.md#trusted-networks)).

## Android

The app notices network changes through upstream's network callback while it runs. While paused it may be stopped, so Android wakes it when a network becomes available, and a check every 15 minutes catches a move to mobile data that was already connected. Neither exists while not paused. It reads the Wi-Fi name with the location permission (Allow All The Time, because checks run in the background) and location turned on; without it, the router check decides alone. Add Trusted Network asks for location, and Trusted Networks offers Allow All The Time. The router check ends after five seconds whatever the other side does, and neither the switch, the status nor the Quick Settings tile waits for it.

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

`home` is `pause` or `exit`.

Android's Always-on VPN starts ZTNET's service after a restart, and the firewall runs in it. The tunnel stays off then if the member turned ZTNET off or it is paused. The Quick Settings tile stays on while paused, and a tap turns ZTNET off.

## Checks

| Command | Does |
| --- | --- |
| `go test ./libtailscale/trusted` (in `apps/apk/`) | The shared decisions (`spec/trusted/vectors.json`), the router check match, the list and the saved state |
| `scripts/test-trusted.sh --vectors-only` (in `make test`) | The same decisions in the Linux `ztnet` command |
| `sudo scripts/test-trusted.sh` (CI) | The Linux flow in network namespaces with stand-ins for `tailscale`, `ip`, `nmcli` and the local API, and a TLS server as the router: pause, resume, `ztnet up` at home, a `ztnet down` that stays down, a copied Wi-Fi name, a copied certificate, a silent and a slow router, a full disk, networks without an IPv4 default route, a tunnel route to the router, the setting, Exit Node Off |

Not covered yet, for the owner on real devices: battery use while paused, home Wi-Fi to mobile data and back on a phone (Doze, a stopped app), a real router's HTTPS key, and a desktop with NetworkManager.
