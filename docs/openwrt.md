# ZTNET on OpenWrt

The `ztnet` package joins an OpenWrt 25.12 router to the private network, advertises its LAN and lets LAN devices reach and resolve tailnet devices (#15). It is upstream `tailscaled` slimmed with upstream's own build tags, a `ztnet` command, a procd service and a UCI config. Why it looks like this, and what it measured: [ADR-005](adr/005-openwrt-router-component.md). There is no user interface; Headquarter bundling comes in #28.

## What the Package Holds

| Path | What it is |
| --- | --- |
| `/usr/sbin/tailscaled` | Upstream tailscaled with the CLI built in, from `scripts/openwrt-tailscaled.sh` |
| `/usr/sbin/tailscale` | A link to `tailscaled`, which acts as the CLI under this name |
| `/usr/sbin/ztnet` | The setup command, from `apps/openwrt/files/ztnet` |
| `/etc/init.d/ztnet` | The procd service: `tailscaled` and the name refresh |
| `/etc/config/ztnet` | The settings below (`0600`), kept by sysupgrade |
| `/etc/ztnet/` | tailscaled's state, the node key included (`0700`), kept by sysupgrade |

It depends on `kmod-tun`, `ca-bundle`, `firewall4`, `dnsmasq` and `jsonfilter`. It cannot be installed next to OpenWrt's own `tailscale` package, which uses the same paths.

## Setup

```sh
apk add --allow-untrusted ./ztnet_<version>_<arch>.apk
ztnet setup --login-server https://headscale.example.lan --auth-key-file - < auth-key
```

Leave out `--login-server` for hosted Tailscale. The key is read from a file or standard input and handed to `tailscale up` as `--auth-key=file:<path>`, so it never appears in a process list. Setup then:

1. Turns the service on (`enabled`, `login_server`) and starts `tailscaled`.
2. Runs `tailscale up` with the LAN subnets as advertised routes, `--accept-dns=false` and `--netfilter-mode=off`.
3. Adds the fw4 zone `ztnet` on `tailscale0`, with forwarding to and from `lan`.
4. Points dnsmasq at the tailnet's names.

Approve the advertised routes on the control server afterwards (Tailscale admin console, or `headscale nodes approve-routes`).

| Command | What it does |
| --- | --- |
| `ztnet setup --auth-key-file <path\|-> [--login-server <url>]` | Joins the network (above) |
| `ztnet apply` | Applies `/etc/config/ztnet` again; a config reload runs it |
| `ztnet refresh` | Reads the tailnet's device names for the LAN now |
| `ztnet status` | `tailscale status` |
| `ztnet off` | `tailscale down`, stops and disables the service, removes the fw4 zone and the names; `ztnet setup` turns it on again |

Removing the package runs `ztnet off` and keeps `/etc/config/ztnet` and `/etc/ztnet/`, so the router keeps its node identity.

## Settings

`/etc/config/ztnet`, section `ztnet 'main'`:

| Option | Default | Meaning |
| --- | --- | --- |
| `enabled` | `0` | Set by `ztnet setup`; the service does nothing until then |
| `login_server` | empty | The Headscale server; empty for hosted Tailscale |
| `port` | `41641` | tailscaled's UDP port |
| `advertise_network` | `lan` | OpenWrt networks whose IPv4 subnets are advertised (a list) |
| `accept_routes` | `0` | Use routes other routers advertise. Leave off when homes share a LAN subnet |
| `lan_dns` | `1` | LAN devices resolve tailnet names through the router |
| `names_refresh` | `15` | Minutes between reads of the tailnet's device names |
| `router_access` | `0` | Let tailnet devices reach the router's own services (web interface, SSH) |

Change a setting with `uci set ztnet.main.<option>=<value> && uci commit ztnet && /etc/init.d/ztnet reload`. A new `port` or `names_refresh` takes a restart: `/etc/init.d/ztnet restart`.

## Tailnet Names

The binary leaves out upstream's MagicDNS resolver to save 3 MiB. Instead `ztnet` writes `/tmp/hosts/ztnet` (RAM) from `tailscale status`, dnsmasq answers from it, and names under the tailnet's suffix never go to the upstream resolver. The service rewrites the file every `names_refresh` minutes, so a new or renamed device can take that long to resolve on the LAN; `ztnet refresh` reads it at once. Only full names resolve (`nas.tailnet.example`), not bare ones.

## Logs

tailscaled's own lines go to `logread` (`logread -e tailscaled`). Log upload to Tailscale and network flow logs are compiled out, so the router sends neither.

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

`scripts/openwrt-tailscaled.sh` takes the tailscale.com version from `android/go.mod`, so an upstream sync moves the router too. Architectures: `x86_64`, `aarch64_*`, `arm_cortex-a*` (ARMv7 with VFP), `mipsel_24kc`, `mipsel_74kc`, `mips_24kc`. `scripts/openwrt-apk.sh` needs Docker (apk-tools 3 `mkpkg` from a pinned Alpine image). The package is unsigned and installs with `--allow-untrusted` until a signed feed exists.

## Test

```sh
sudo scripts/test-openwrt.sh dist/ztnet_0.1.0_x86_64.apk dist/tailscaled-x86_64 headscale
```

Boots an OpenWrt 25.12 x86_64 container (procd, netifd, fw4, dnsmasq), runs a Headscale 0.29 server and a second tailnet device next to it, and a LAN device behind it, joined by veth pairs. It checks the install, `ztnet setup`, the advertised route, LAN to tailnet and tailnet to LAN, the router closed to the tailnet, the LAN's normal routing, tailnet names and `ztnet refresh`, a service restart, an upgrade that keeps the config, `ztnet off` and removal. It prints the installed size and tailscaled's memory. Get Headscale with `go install github.com/juanfont/headscale/cmd/headscale@v0.29.8` (`CGO_ENABLED=0`).

Not covered: real router hardware (flash, RAM on MIPS, routing throughput), sysupgrade, hosted Tailscale and a reachable relay.
