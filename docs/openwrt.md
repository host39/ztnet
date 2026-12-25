# ZTNET on OpenWrt

The `ztnet` package joins an OpenWrt 25.12 router to the private network, advertises its LAN and lets LAN devices reach and resolve tailnet devices (#15). It is upstream `tailscaled` slimmed with upstream's own build tags, a `ztnet` command, a procd service and a UCI config. Why it looks like this, and what it measured: [ADR-005](adr/005-openwrt-router-component.md). When the person asks for it, the same setup step adds the Headquarter device agent (#28). There is no user interface.

## What the Package Holds

| Path | What it is |
| --- | --- |
| `/usr/sbin/tailscaled` | Upstream tailscaled with the CLI built in, from `scripts/openwrt-tailscaled.sh` |
| `/usr/sbin/tailscale` | A link to `tailscaled`, which acts as the CLI under this name |
| `/usr/sbin/ztnet` | The setup command, from `apps/openwrt/files/ztnet` |
| `/etc/init.d/ztnet` | The procd service: `tailscaled` and the name refresh |
| `/etc/config/ztnet` | The settings below (`0600`), kept by sysupgrade |
| `/usr/share/ztnet/headquarter-agent.pin` | The Headquarter agent release this package bundles, from `apps/openwrt/headquarter-agent.pin` |
| `/etc/ztnet/` | tailscaled's state, the node key included (`0700`), kept by sysupgrade |

It depends on `kmod-tun`, `ca-bundle`, `firewall4`, `dnsmasq` and `jsonfilter`. It cannot be installed next to OpenWrt's own `tailscale` package, which uses the same paths.

## Setup

```sh
apk add --allow-untrusted ./ztnet_<version>_<arch>.apk
ztnet setup --login-server https://headscale.example.lan --auth-key-file - < auth-key
```

Make the auth key with the tag `tag:router` (on Headscale `headscale preauthkeys create --user <admin user id> --tags tag:router`). The tailnet sees the whole home network as one device, the router: without a tag that device belongs to whoever made the key, and every visitor and gadget at home reaches what they may reach. `ztnet setup` and `ztnet status` warn when the router has no tag. The tag limits nothing under a policy that allows everything ([docs/access.md](access.md)). Under the reference policy a tagged router reaches only `tag:lab`, so a Headquarter hub that the router reaches over the tailnet needs that tag or a rule of its own.

Leave out `--login-server` for hosted Tailscale. The key is read from a file or standard input and handed to `tailscale up` as `--auth-key=file:<path>`, so it never appears in a process list. Setup then:

1. Turns the service on (`enabled`, `login_server`) and starts `tailscaled`.
2. Runs `tailscale up` with the LAN subnets as advertised routes, `--accept-dns=false` and `--netfilter-mode=off`.
3. Adds the fw4 zone `ztnet` on `tailscale0`, with forwarding to and from `lan`.
4. Points dnsmasq at the tailnet's names.

Approve the advertised routes on the control server afterwards (Tailscale admin console, or `headscale nodes approve-routes`).

| Command | What it does |
| --- | --- |
| `ztnet setup --auth-key-file <path\|-> [--login-server <url>]` | Joins the network (above); with `--hub` it also adds the Headquarter agent (below) |
| `ztnet apply` | Applies `/etc/config/ztnet` again; a config reload runs it |
| `ztnet refresh` | Reads the tailnet's device names for the LAN now |
| `ztnet status` | `tailscale status` |
| `ztnet off` | `tailscale down`, stops and disables the service, removes the fw4 zone and the names; `ztnet setup` turns it on again |

Removing the package runs `ztnet off` and keeps `/etc/config/ztnet` and `/etc/ztnet/`, so the router keeps its node identity.

## With the Headquarter Agent

```sh
ztnet setup --login-server https://headscale.example.lan --auth-key-file auth-key \
  --hub hub.example.lan:3443 --enroll-token-file - < token
```

| Option | Meaning |
| --- | --- |
| `--hub <host:port>` | The Headquarter hub's device listener |
| `--enroll-token-file <path\|->` | The Headquarter enrollment token from the portal, from a file or standard input; only one of the two secrets can come from standard input |
| `--agent-package <file>` | Install the agent from this `.apk` instead of downloading it; it must still match the pin |

Without `--hub` nothing of Headquarter is installed. With it, setup joins the network first, because the hub may be reachable only over it, and then:

1. Takes the pinned agent package for the router's architecture from Headquarter's GitHub release and checks its SHA-256. An agent that is already installed, for example built into the firmware image, is used as it is.
2. Checks that the pair fits (below) and installs the package. A released package also brings Headquarter's signed feed, which carries later agent updates.
3. Sets `hub` in `/etc/config/headquarter-agent` and allows the command `tailnet.refresh`. Every field stays allowed on the device, system logs included (`logs.logread`, which carries `tailscaled`'s own lines, and `net.tailnet`); the owner shares each one on the hub.
4. Enrolls the agent, unless it is enrolled already, and starts it.

`tailnet.refresh` makes the agent run `ztnet refresh`, so Headquarter can have the router read new device names at once. Like every Headquarter command it runs only after the owner turns it on for the router on the hub.

`ztnet off` and removing the `ztnet` package leave the agent alone; remove it with `apk del headquarter-agent`.

`apps/openwrt/headquarter-agent.pin` names the version and each OpenWrt architecture's SHA-256, taken from that release's `release.json`. Headquarter has not published a release yet, so the pin is empty and `ztnet setup --hub` joins the network and then stops with "this ZTNET package names no Headquarter agent release yet".

### Where the Pair Fits

Setup installs the agent only on a router with 128 MB of RAM or more (`MemTotal` of at least 100 MiB) and enough free flash: one and a half times the package's size, for what jffs2 and ubifs make of it, plus 512 KiB to spare. Otherwise it says so and leaves the router joined without the agent, which stays available on its own from Headquarter.

| | ZTNET | Agent | Together |
| --- | --- | --- | --- |
| jffs2 overlay, `mips_24kc` (estimated) | 6.4 MiB | 0.9 MiB | 7.3 MiB |
| Memory, x86_64 container, idle | 22 to 34 MiB | about 5 MiB | 27 to 39 MiB |

The agent's flash figure is Headquarter's own estimate for its size-tuned build; the memory figure is a plain release build in the test below. Neither is from a real router yet.

## Settings

`/etc/config/ztnet`, section `ztnet 'main'`:

| Option | Default | Meaning |
| --- | --- | --- |
| `enabled` | `0` | Set by `ztnet setup`; the service does nothing until then |
| `login_server` | empty | The Headscale server; empty for hosted Tailscale |
| `port` | `41641` | tailscaled's UDP port |
| `advertise_network` | `lan` | OpenWrt networks whose IPv4 subnets are advertised (a list) |
| `accept_routes` | `0` | Use routes other routers advertise. Leave off when homes share a LAN subnet. Under the reference policy a tagged router needs a rule for the other home's subnet |
| `lan_dns` | `1` | LAN devices resolve tailnet names through the router |
| `names_refresh` | `15` | Minutes between reads of the tailnet's device names |
| `router_access` | `0` | Let tailnet devices reach the router's own services (web interface, SSH) |

Change a setting with `uci set ztnet.main.<option>=<value> && uci commit ztnet && /etc/init.d/ztnet reload`. A new `port` or `names_refresh` takes a restart: `/etc/init.d/ztnet restart`.

## Tailnet Names

The binary leaves out upstream's MagicDNS resolver to save 3 MiB. Instead `ztnet` writes `/tmp/hosts/ztnet` (RAM) from `tailscale status`, dnsmasq answers from it, and names under the tailnet's suffix never go to the upstream resolver. The service rewrites the file every `names_refresh` minutes, so a new or renamed device can take that long to resolve on the LAN; `ztnet refresh` reads it at once. Only full names resolve (`nas.tailnet.example`), not bare ones.

The router takes only plain host names from the control server. It keeps the first tailnet suffix it accepts after `ztnet setup` and refuses any other until a person runs `ztnet setup` again, with a line in the system log (`logread -e ztnet`). Only device names under that suffix resolve, so devices that another tailnet shares with yours do not. While the control server cannot be reached, the rule and the names stay as they were.

## Backup and Restore

OpenWrt's own backup covers ZTNET, with no code of ours: `/etc/config/ztnet` and `/etc/ztnet/` are on its keep list. In LuCI use System, Backup / Flash Firmware, or on the command line:

```sh
sysupgrade -b /tmp/router-backup.tar.gz   # copy it off the router
sysupgrade -r /tmp/router-backup.tar.gz   # on the same router after a reset, with the ztnet package installed, then reboot
```

The restored router is the same tailnet device with the same settings. Keep the file private: it holds the router's node key, so whoever has it can join the network as this router. It also holds the router's other secrets, such as Wi-Fi passwords. Do not restore it to a second router while the first one is in use. Phones and computers have their own backup, without keys (#52).

## One Network Through ProtonVPN

One network of the router, for example guest Wi-Fi, can use ProtonVPN while the rest keeps the normal uplink (#49, [ADR-007](adr/007-provider-exits.md)). The code is proton-pack's [OpenWrt package](https://github.com/atb00ker/proton-pack/blob/main/apps/openwrt/README.md), installed next to `ztnet`. The router keeps a WireGuard tunnel to a Proton server handed out by the same proton-pack container that runs the lab's exit node ([exit-proton.md](exit-proton.md)), and never holds the Proton account.

Install and register it as its README describes, then choose the network:

```sh
uci set proton-pack.main.source='guest'   # lan by default
uci set proton-pack.main.enabled='1'
uci commit proton-pack
/etc/init.d/proton-pack enable
/etc/init.d/proton-pack restart
```

- Tailnet addresses and the router's other networks never go into the tunnel: its rules come after `tailscaled`'s.
- While the tunnel is down the chosen network has no internet. Its IPv6 internet traffic is always refused, because Proton carries IPv4 only.
- DNS of the chosen network is answered inside the tunnel, so its devices do not resolve tailnet or local names. If the chosen network is the LAN and needs those names, set `proton-pack.main.dns` to `0`; its DNS queries then leave through the normal uplink.

On top of the `ztnet` package this takes about 0.1 MiB of flash: 98 KB of packages (`kmod-wireguard` with its dependencies 72 KB, `wireguard-tools` 26 KB, sizes of the OpenWrt 25.12.0 packages for `mips_24kc` and `mipsel_24kc`) and 11.5 KB of script. The watcher uses about 1.1 MB of memory, nearly all of it BusyBox shared with the router's other shells (measured in the `x86_64` container; a small router is not measured yet).

## Logs

tailscaled's own lines go to `logread` (`logread -e tailscaled`), its verbose ones included, and some of those name accepted connections between tailnet addresses. A Headquarter hub receives them when you share the router's log. Log upload to Tailscale and network flow logs are compiled out, so the router sends neither.

## Routers With 16 MB of Flash

The package takes about 6.3 MiB on a jffs2 overlay (`mipsel_24kc`), which a stock 25.12 image leaves free on some 16 MB routers only. Check with `df -h /overlay` before installing. Where it does not fit, build a firmware image with the package inside, where it takes about 3.9 MiB of squashfs, using OpenWrt's Image Builder for the router's target:

```sh
make image PROFILE=<router profile> PACKAGES="ztnet" \
  FILES=<files dir>   # optional: a prepared /etc/config/ztnet
```

with the `ztnet` apk copied into the Image Builder's `packages/` directory first. Flashing a custom image replaces the router's firmware: keep the stock image at hand. This path is documented, not yet tested on a real router. 8 MB routers are not supported.

## Building

```sh
scripts/openwrt-tailscaled.sh mipsel_24kc dist/tailscaled-mipsel_24kc
scripts/openwrt-apk.sh 0.1.0 mipsel_24kc dist/tailscaled-mipsel_24kc dist
```

`scripts/openwrt-tailscaled.sh` takes the tailscale.com version from `apps/apk/go.mod`, so an upstream sync moves the router too. Architectures: `x86_64`, `aarch64_*`, `arm_cortex-a*` (ARMv7 with VFP), `mipsel_24kc`, `mipsel_74kc`, `mips_24kc`. `scripts/openwrt-apk.sh` needs Docker (apk-tools 3 `mkpkg` from a pinned Alpine image). The package is unsigned and installs with `--allow-untrusted` until a signed feed exists.

## Test

```sh
sudo scripts/test-openwrt.sh dist/ztnet_0.1.0_x86_64.apk dist/tailscaled-x86_64 headscale \
  headquarter-agent_0.1.0_x86_64.apk ../proton-pack/apps/openwrt/files wireguard
```

Boots an OpenWrt 25.12 x86_64 container (procd, netifd, fw4, dnsmasq), runs a Headscale 0.29 server and a second tailnet device next to it, and a LAN device behind it, joined by veth pairs. It checks the install, `ztnet setup`, the advertised route, LAN to tailnet and tailnet to LAN, the router closed to the tailnet, the LAN's normal routing, tailnet names and `ztnet refresh`, a service restart, OpenWrt's backup and restore after a wipe, an upgrade that keeps the config, `ztnet off` and removal. With a Headquarter agent package as the last argument (Headquarter's `scripts/agent-apk.sh` builds one) it also checks `ztnet setup --hub` against a stand-in hub: no token, no pinned release, a package that does not match the pin, too little RAM and too little flash are each refused; then the agent is installed and enrolled with `logs.logread`, `net.tailnet` and `tailnet.refresh` in its device policy, `tailnet.refresh` brings a renamed device's name to the LAN, and a second setup keeps the enrollment. It prints the installed sizes and the memory of both. With proton-pack's OpenWrt files and a directory holding a static `wg` and OpenWrt's `wireguard.sh` (CI builds and downloads both) it adds a guest network and a stand-in Proton server, and checks that only the chosen network and its DNS use the tunnel, that nothing of it leaves through the uplink with the server silent, the interface down or the service stopped, and the same with the LAN chosen. A kernel without WireGuard needs a static `wireguard-go` in that directory; a kernel without IPv6 skips the IPv6 leak check. Get Headscale with `go install github.com/juanfont/headscale/cmd/headscale@v0.29.8` (`CGO_ENABLED=0`).

Not covered: real router hardware (flash, RAM on MIPS, routing throughput), a firmware upgrade with sysupgrade, a real Proton server, hosted Tailscale, a reachable relay, a real hub, and the agent download from a Headquarter release, which waits for the first one.
