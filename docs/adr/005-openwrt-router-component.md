# ADR-005: Minimal OpenWrt Router Component

## Status

Accepted (#15). The owner answered on 2026-12-20: size comes first, 16 MB flash routers are the target, 8 MB routers are welcome but not required, and tailnet names may reach the LAN late (15 to 30 minutes) to keep the build small. The other defaults below may still be changed by the owner.

## Context

The requirements ask for a small OpenWrt router that joins the private network, makes its LAN reachable and lets LAN devices reach private services, without slowing routine routing. Using the router as an exit is low priority, and sending one interface's internet traffic through an exit is optional. [ADR-001](001-upstream-and-headscale-compatibility.md) keeps ZTNET a thin layer over the official Tailscale client, and [ADR-003](003-firewall-enforcement.md) keeps the router on fw4 with no per-device rules.

Upstream's default Linux build is the reason routers struggle: at tailscale.com v1.106.7, `tailscaled` with the CLI built in is 41 MiB for `mipsel_24kc` (about 12 MiB on a jffs2 overlay). Most of it is features a router never uses: SSH, Taildrop, Drive, the web client, Serve and Funnel, AWS and Kubernetes support, the userspace network stack and more. Upstream already lets a build leave each of them out with `ts_omit_*` build tags (`go run ./cmd/featuretags --list`).

## Decision

### The Binary

`scripts/openwrt-tailscaled.sh` builds upstream `tailscaled` with the CLI built in, from the `tailscale.com` version `apps/apk/go.mod` names, so the router and the Android app always run the same release. It keeps only these upstream features and leaves out every other one:

| Feature | Why the router keeps it |
| --- | --- |
| `osrouter` | Kernel TUN, addresses and routes |
| `nattraversal` | Direct connections through NAT (STUN, hole punching) |
| `cli` | `tailscale` is the same binary, linked by name |
| `advertiseroutes` | Advertise the LAN subnets |
| `useroutes` | Off by default; lets two homes reach each other's LANs when turned on |
| `ipnbus` | `tailscale up` waits for login |
| `unixsocketidentity` | Only root may change tailscaled through its socket |
| `bakedroots` | Let's Encrypt roots if the router's CA bundle is missing |

Left out on purpose:

- **Log upload (`logtail`) and network flow logs (`netlog`).** The router cannot send its logs to Tailscale or record traffic, whatever the control server asks ([ADR-004](004-no-traffic-logs.md)). Its own lines go to `logread` like every OpenWrt service. That includes the verbose ones (`[v1]`, `[v2]`), some of which name accepted connections between tailnet addresses: upstream's usual build drops them inside `logtail`, and the owner chose on 2026-12-25 to keep them.
- **MagicDNS resolver.** Upstream answers `100.100.100.100` only through its userspace network stack (gVisor), which adds 3 MiB. See Tailnet Names below.
- **Tailnet Lock, health warnings, port mapping, exit node use and exit node offering.** Size first. A router without Tailnet Lock still joins a locked tailnet once an administrator signs it; it does not check peer signatures itself.

### Measured Size

`scripts/openwrt-tailscaled.sh` and `scripts/openwrt-apk.sh` at tailscale.com v1.106.7 (Go 1.27.4). The squashfs column is xz in 256 KiB blocks, as in an OpenWrt image; the jffs2 column is zlib in 4 KiB pages, as on a NOR overlay. Both are estimates from the binary, not from a flashed router.

| Architecture | Binary | Package | In a squashfs image | On a jffs2 overlay |
| --- | --- | --- | --- | --- |
| `mipsel_24kc` | 15.1 MiB | 5.1 MiB | 3.9 MiB | 6.3 MiB |
| `mips_24kc` | 15.1 MiB | 5.1 MiB | 3.8 MiB | 6.4 MiB |
| `aarch64_cortex-a53` | 12.9 MiB | 5.0 MiB | 3.9 MiB | 5.9 MiB |
| `arm_cortex-a7_neon-vfpv4` | 13.4 MiB | 5.3 MiB | 4.1 MiB | 6.2 MiB |
| `x86_64` | 14.0 MiB | 5.5 MiB | 4.6 MiB | 6.5 MiB |

Upstream's default build of the same version for `mipsel_24kc` is 41 MiB with the CLI (29 MiB without it, about 12 MiB on jffs2).

- **16 MB flash.** A stock OpenWrt 25.12 image leaves roughly 5 to 8 MiB of overlay depending on the device, so installing the package on the overlay (about 6.3 MiB) fits only on some of them. The reliable path is a custom image with the package built in through OpenWrt's Image Builder, where the binary takes about 3.9 MiB of squashfs ([docs/openwrt.md](../openwrt.md)).
- **8 MB flash.** Not supported. A current OpenWrt image alone takes most of 8 MB, and these routers usually have 64 MB of RAM or less.

Memory, measured in the end-to-end test (x86_64 container, two tailnet devices, idle after setup): 22 to 26 MiB resident, 9 to 12 MiB of it heap; the rest is the binary's pages, which the kernel can drop and read again. 32-bit routers should need less heap; the figure on real MIPS hardware is still to be measured on the owner's router.

### Tailnet Names for the LAN

dnsmasq answers tailnet names from a hosts file in RAM (`/tmp/hosts/ztnet`, in the directory OpenWrt's dnsmasq already reads) that `ztnet` writes from `tailscale status`, and never forwards names under the tailnet's suffix upstream. The service refreshes it every `names_refresh` minutes (15 by default) and `ztnet refresh` refreshes it at once; Headquarter can trigger that on demand through the agent's `tailnet.refresh` command (#28). A new or renamed device may take up to one interval to resolve on the LAN; addresses reach it at once.

### Routing and Firewall

- `tailscale up --netfilter-mode=off --accept-dns=false`: tailscaled adds no nftables table and leaves the router's resolver alone. fw4 owns the firewall and dnsmasq owns DNS.
- One fw4 zone `ztnet` on `tailscale0`: forwarding to and from `lan`, masquerade (tailnet devices need no route back to LAN devices), MSS clamping, input rejected unless `router_access` is on, so the router's own web interface and SSH stay closed to the tailnet by default.
- The LAN's IPv4 subnets are advertised (`advertise_network`, `lan` by default). The control server still approves them.
- Accepting other routers' routes is off by default: overlapping LAN subnets (two homes on `192.168.1.0/24`) would take over the router's own LAN.

### Exits

- **Router as an exit:** not built (low priority); `advertiseexitnode` stays out of the binary.
- **One interface's internet traffic through an exit:** not built. Upstream's exit node mode moves the whole router's default route, not one interface's. OpenWrt's own WireGuard and policy-based routing (`pbr`) already send one interface through a tunnel without ZTNET code; provider exits wait on #14.

## Consequences

- The package targets OpenWrt 25.12 (apk) only. It is unsigned until a signed feed exists, like Headquarter's.
- Upstream sync moves the router to the new release automatically, because the version comes from `apps/apk/go.mod`. A feature upstream adds later is left out unless it is added to the list.
- Real flash and RAM on the owner's router, routing throughput and sysupgrade are still unverified; the issue stays open for them.

## References

- Upstream feature tags: `feature/featuretags` and `cmd/featuretags` in tailscale.com v1.106.7.
- quad-100 DNS through netstack: `net/tstun/wrap.go` and `wgengine/netstack` in the same version.
- Headquarter's OpenWrt packaging (host39/headquarter#14), whose apk build and container test this follows.
