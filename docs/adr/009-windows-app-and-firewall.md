# ADR-009: The Windows App and Its Firewall

## Status

Accepted (#34). The owner approved Windows on 2026-12-23. The defaults listed at the end may still be changed by the owner. How it is used: [docs/windows.md](../windows.md).

[ADR-011](011-core-and-optional-agents.md) records the future Windows firewall handoff to Palladium. [#140](https://github.com/host39/ztnet/issues/140) awaits the owner. This record continues to describe the current Windows service.

## Context

[ADR-003](003-firewall-enforcement.md) settled one rule model for every platform and parked Windows. The member's window already exists for Linux ([desktop.md](../desktop.md)) as a Tauri app that talks to a local service. Windows needs the same rules, the same screens and the same failure behavior: what is blocked stays blocked when ZTNET's own code stops.

The owner also decided on 2026-12-23 that nothing is signed with a developer account, and that ZTNET on macOS has no firewall (#35 is closed), because Apple's content filter needs a paid account.

## Decision

### Filters, Not a Driver

One service, `ztnet.exe`, writes filters into the Windows Filtering Platform from user space. It installs no driver, because Windows loads only drivers signed through Microsoft. It never reads or changes a rule of Windows Firewall or of tailscaled. A block in any of them stays a block, and what ZTNET opens never opens what another one blocks.

ZTNET owns one provider and one sublayer. Within it the heaviest matching filter decides:

| Weight | Filters |
| --- | --- |
| 10 | Always open: this computer, Windows services, DNS, the tailnet and its accepted routes, the local network |
| 5 | An Only These Sites app's own addresses |
| 1 | The app's block |

Filters sit on the connect and accept layers for IPv4 and IPv6. A change to them makes Windows judge open connections again, so a new block also cuts a connection that is already open. Each change is one transaction. Without a rule that blocks there is no filter at all.

### Which Program Is an App

A rule names a program's full path or a Store app's package family name. A package stands for the programs in its folder. Programs that keep each version in a folder of its own (`app-1.2.3`, and the shared WebView2) keep their rule through an update. A rule for an app does not reach the web pages it shows with the shared WebView2, whose program has a rule of its own. A rule for a program that is not there is refused, because it would only look like protection.

### Only These Sites

CIDRs are filters. For names the service listens to the DNS answers Windows' own resolver reports through event tracing, and looks the listed names up itself every five minutes. A listed name's address stays open for an hour, since the events carry no lifetime. The answer and the program's first connection race each other, so the first try to a new subdomain may fail.

### Failure and Restart

Rules are persistent filters: they hold through a crash or a stop of the service and are in place when Windows starts. The addresses learned for names belong to the service's session and vanish with it, so a limited app loses its named sites and gains nothing.

### Who May Change Rules

The service listens on two named pipes under a prefix that only administrators and services can create, so no other program can pose as it. People signed in to the computer may connect. A caller that is not at the screen (Remote Desktop, SSH, a background task) has 60 seconds to confirm a change of rules, as on Linux.

### The Network

The network itself is the official Tailscale app, installed by the member and never bundled. The service asks its local API as the member, since on Windows a network belongs to the person who joined it, and keeps it running with no window open. Disconnecting takes that person too: to pause by itself the service acts for whoever is signed in to Windows. The firewall works without it. Trusted networks follow [ADR-008](008-pause-on-trusted-networks.md) with the same shared test vectors.

### The Package

One installer per computer (NSIS, `apps/exe/`), with the window from `apps/dca/` and the service. It is unsigned, so Windows SmartScreen warns before it runs.

## Alternatives

| Alternative | Why not |
| --- | --- |
| A WFP callout driver | Could wait for DNS answers and send an app around the exit node, but needs Microsoft's signing |
| Rules of Windows Firewall | An allow rule there does not beat its block rules, so Only These Sites cannot be expressed, and its rules are the member's own |
| A DNS server or proxy of ZTNET's own | Changes the computer's DNS settings and breaks name resolution when it stops |

## Consequences

- Skip Exit Node does not exist on Windows. Windows picks the way of a connection before it knows the app, and only a driver could change it. The service refuses such a rule and the app hides the switch.
- A browser that uses its own encrypted DNS hides names, as on Linux. The five-minute lookup covers the listed names themselves and their `www.` name, not other subdomains.
- An address opened for one name is open for every site on that address, as on the other platforms.
- The rules are for programs that do not try to get around them: a copy of a program under another path has no rule.
- `packages/windows` is the one crate with unsafe code, because the Windows calls need it. Everything decided is outside it and tested on every system.

## Defaults the Owner May Change

- Everyone signed in at the computer may manage it, without a group as on Linux.
- Rules and trusted networks belong to the computer, not to one of its users.
- The uninstaller keeps the rules for a later install unless the member ticks deleting the app's data. The filters always go.
