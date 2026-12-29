# The Firewall on Android

ZTNET enforces per-app firewall rules on Android inside its own VPN service (#33), because Android runs one VPN at a time. The design and its reasons are [ADR-003](adr/003-firewall-enforcement.md); Linux is in [firewall.md](https://github.com/atb00ker/palladium/blob/main/docs/firewall.md). The screens are in [android.md](android.md).

## Rules

The rule document is the one Linux uses, and [`spec/firewall/vectors.json`](../spec/firewall/vectors.json) checks both implementations. On Android `app` is a package name and `networks` applies.

```json
{
  "apps": [
    { "app": "org.mozilla.firefox", "mode": "limit", "sites": ["example.com", "192.0.2.0/24"] },
    { "app": "com.example.game", "mode": "block" },
    { "app": "com.example.chat", "mode": "allow", "networks": { "wifi": true, "mobile": false }, "skip_exit": true }
  ]
}
```

| Mode | Effect |
| --- | --- |
| `allow` | Allow Everything |
| `block` | Block Everything: no internet; the tailnet, the LAN and DNS stay open |
| `limit` | Only These Sites: the listed domains (with their subdomains) and CIDRs, plus the tailnet, the LAN and DNS |

The LAN is the subnet of the underlying network's interface, none wider than `/8` for IPv4 or `/48` for IPv6.

`networks` blocks the app's internet on Wi-Fi or on mobile data whatever the mode. `skip_exit` sends the app's internet traffic outside the exit node while its mode still applies. An app without a rule is allowed, and so is everything that is not an app (UIDs below 10000, such as the system's own resolver). Apps that share a UID share the rule of the first of their packages that has one.

The firewall runs while some app has a rule, unless the member turned it off (Network Only), and only on Android 10 or later. Off keeps the rules (`firewall-off` beside them says so). The document is validated before anything changes; a refused document leaves the rules in force. It is saved in the app's no-backup storage (`files/firewall/firewall.json` under `noBackupFilesDir`), so it is not copied by Android backups. A copy of the last saved document lies beside it (`firewall.json.good`). When the rules cannot be read, that copy holds, or no rule at all, the damaged file is kept as `firewall.json.broken`, the Firewall screen says so, and the next document that is saved repairs it. The list of trusted networks is treated the same way.

## How It Works

| Part | Role |
| --- | --- |
| VPN routes | While the firewall is on, the VPN takes `0.0.0.0/0` and `::/0` and holds every app except ZTNET itself. IPv6 is routed also while the network has none, so a network that gets it cannot carry an app past the filter; until then the forwarder refuses it at once (a reset for TCP, port unreachable for UDP). The inherited split tunnelling list (and its managed configuration form) is read as Skip Exit Node instead |
| Filter (`apps/apk/libtailscale/firewall`) | Wraps the TUN device in front of Tailscale's packet path; `tailscale.com` is unchanged. For each new TCP or UDP flow it asks `ConnectivityManager.getConnectionOwnerUid` for the owner, maps the UID to its packages, reads Wi-Fi or mobile data from the underlying network, and decides with the shared rule model. The decision is kept per flow until five idle minutes pass, the rules change or the network changes, and for one second when Android did not name the owner |
| Tailscale | Gets the tailnet, the subnet routes accepted from peers, MagicDNS, and the internet while an exit node is on and the app does not skip it |
| Forwarder | A gVisor network stack that ends every other allowed flow (the internet in firewall-only mode and for Skip Exit Node, and the LAN) and opens it again from a socket passed to `VpnService.protect` |
| DNS | Answers to this device's own questions on their way back to the apps (UDP, and TCP when one segment holds the message) are read; the A and AAAA records of the asked name, CNAMEs followed, are kept with their TTL (at least 60 seconds, at most seven days, far above what sites use). Android resolves names in its own resolver process, so like on Linux an address learned for a name counts for every app that lists the name |
| Activity | Blocked attempts with app, destination, the domain when DNS showed one, and the reason (`app`, `network`, `sites`). Repeats fold into one entry; at most 1000 entries and 7 days, saved next to the rules every 30 seconds, never sent anywhere |

Firewall-only mode needs no tailnet: when Tailscale has no tunnel up (signed out or disconnected) and the VPN service runs, ZTNET builds a VPN of its own (`10.233.233.1/32`, `fd00:ec7e:2::1/128` and the underlying network's DNS servers) and forwards everything it allows. It is rebuilt when the underlying DNS servers change, and replaced by Tailscale's tunnel when that comes up. Android refuses a loopback or unspecified DNS server, so those are left out, and when the network names no other, ZTNET gives the VPN Google's public servers, which upstream also falls back to.

A new VPN is built before the old one is closed, when the tunnel pauses, goes off or comes back, so no moment passes unfiltered. When a build fails, the old VPN stays with its filter, the Firewall screen says why, and ZTNET tries again after a few seconds and then less often, up to every five minutes. When the VPN with the tunnel cannot be built, the service stays and runs the firewall alone. Combined mode is the same filter in front of Tailscale's tunnel.

## Limits

| What | Most | When it is reached |
| --- | --- | --- |
| UDP flows the forwarder carries | 256 for one app, 1024 together | The one idle longest is closed: the app's own, or one of the app that holds the most |
| TCP connections the forwarder carries | 256 for one app, 1024 together, each with at most 128 KiB waiting each way | A new one of that app is reset. A connection whose app no longer answers is closed after about two minutes |
| Flow decisions | 16384 | One is dropped and decided again |
| Addresses learned from DNS, and names for each | 8192 and 16, up to 64 of those that rules list | What no rule lists goes first, then what was not used longest |

## Fail Closed and Boot

- If the service stops, Android routes traffic normally unless the member turned on **Always-on VPN** and **Block connections without VPN** for ZTNET in system settings. ZTNET cannot turn them on; `status` reports `isAlwaysOn` and `isLockdownEnabled`, and the Firewall screen asks for them.
- With Always-on VPN, Android starts the service after a reboot, the saved rules load before the VPN is built, and firewall-only mode starts if no tailnet is signed in.
- The member can always open ZTNET and undo a rule: ZTNET's own traffic never passes the filter.

Other apps cannot turn the firewall off: their `DISCONNECT_VPN` stops only the tunnel while it is on ([what other apps can switch](android.md#what-other-apps-can-switch)).

## Control Path

For tests and support, `adb` drives the firewall through a content provider that only holders of the `DUMP` permission (the shell and the system) may call. Package `io.github.host39.ztnet`:

```sh
pkg=io.github.host39.ztnet
adb shell appops set $pkg ACTIVATE_VPN allow          # VPN consent without the dialog
adb shell cmd deviceidle whitelist +$pkg              # lets start-vpn start the service from the background
adb shell "content call --uri content://$pkg.firewall --method set-rules --arg '{\"apps\":[{\"app\":\"com.example.game\",\"mode\":\"block\"}]}'"
adb shell content call --uri content://$pkg.firewall --method start-vpn
adb shell content call --uri content://$pkg.firewall --method status
adb shell content call --uri content://$pkg.firewall --method activity
```

| Method | Result |
| --- | --- |
| `status` | `{"on","enabled","apps","flows","connected","exit","supported","mode","serviceRunning","isAlwaysOn","isLockdownEnabled"}`; `on` is the member's switch and `enabled` whether there is something to enforce; `mode` is `off`, `firewall-only` or `combined`; `error` when the saved rules could not load |
| `rules` | The rule document |
| `set-rules` | Validates, saves and applies the document in `--arg`; returns it |
| `activity` | A list of `{"app","destination","domain","reason","count","first","last"}`, times in Unix seconds |
| `backup`, `restore-preview`, `restore` | Backup and restore ([backup.md](backup.md)) |
| `start-vpn`, `stop-vpn` | Start or stop the VPN service, as the app's on/off switch does |

A refused call answers `error=` with the reason instead of `result=`.

## Known Limits

- **Private DNS.** In automatic mode Android tries DNS over TLS to the VPN's DNS servers, which would hide the names. While some Only These Sites rule lists a domain, the filter drops TCP port 853 to those servers, so Android falls back to plain DNS. With a Private DNS hostname set (strict mode) names stay hidden, and limited apps reach only their CIDRs; the attempts show in Activity. Not yet checked on a phone.
- Names hidden by an app's own encrypted DNS (DNS over HTTPS in a browser) cannot be matched either.
- `getConnectionOwnerUid` names TCP and UDP owners only. ICMP goes to Tailscale for tailnet destinations and is otherwise dropped, so `ping` to the internet does not work while the firewall is on.
- A flow whose owner Android does not name counts as the system's and is allowed. ZTNET asks again after a second, so a blocked app cannot keep such a flow, but a single packet from a socket closed at once can leave.
- A rule change applies to the next packet of every flow, but a TCP connection already forwarded keeps its server side open until it times out.
- All traffic passes ZTNET while the firewall is on, which costs battery; not measured yet.

## Checks

| Check | Covers |
| --- | --- |
| `go test ./libtailscale/firewall` (in `apps/apk/`) | Rule validation, the shared vectors, packet and DNS parsing, Activity, and the filter with the forwarder end to end: stand-in apps on a user space stack reach loopback servers through protected sockets, blocked, limited and Wi-Fi-only apps are stopped, DNS answers open listed domains, and the routing to Tailscale in combined mode and with an exit node |
| `scripts/test-android-firewall.sh <apk>` | On an emulator (CI, Android 10; set `ZTNET_TEST_HOST` to this machine's address for a phone): install, rules through the control path, firewall-only VPN without a tailnet, traffic to a local web server through the filter and the forwarder, rules surviving the app being killed, the screens from Join to a rule changed by hand, and a backup restored after a reinstall |

Not yet checked by a run: blocked and limited real apps on a phone over Wi-Fi and mobile data, combined mode with a real tailnet and exit node, Always-on with lockdown across a reboot, Private DNS, and battery use. They are the acceptance checks of #33 and #10.
