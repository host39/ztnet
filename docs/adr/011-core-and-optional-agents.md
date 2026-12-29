# ADR-011 Core and Optional Agents

## Status

Accepted in [#129](https://github.com/host39/ztnet/issues/129). This decision describes the target architecture. The migration tickets track which pieces have shipped.

## Decision

ZTNET provides private connectivity, DNS, exit selection and trusted-network behavior through the official Tailscale components. [Palladium](https://github.com/atb00ker/palladium) provides the per-application firewall. [Headquarter](https://github.com/host39/headquarter) provides optional reporting. [Proton Pack](https://github.com/atb00ker/proton-pack) provides optional Proton connectivity where the official client does not fit.

Each of the four can be installed and run independently. ZTNET can discover or bundle optional components where the platform permits it. Its core works when all three are absent. The firewall owns its rules and local Activity. ZTNET uses the firewall's published interface when it needs to read or change either.

## Platform Integration

| Platform | Private Network | Firewall | Other Optional Components |
| --- | --- | --- | --- |
| Linux | ZTNET with the upstream Tailscale service | Palladium's separately installed service, with a local integration in ZTNET [#130](https://github.com/host39/ztnet/issues/130) and [#131](https://github.com/host39/ztnet/issues/131) | Headquarter connection and one Proton choice, using the official CLI or Proton Pack as available |
| Android | ZTNET with the upstream VPN service | Standalone Palladium, or the pinned Palladium engine and screens in ZTNET Full, which shares ZTNET's VPN service [#132](https://github.com/host39/ztnet/issues/132) | Headquarter in the Headquarter and Full builds. The lab Proton Pack exit remains available while [#138](https://github.com/host39/ztnet/issues/138) evaluates the phone route |
| Windows | ZTNET with the official Tailscale client | Existing Windows firewall remains part of ZTNET until the owner resumes [#140](https://github.com/host39/ztnet/issues/140) | Existing platform support |
| macOS | ZTNET with the official Tailscale client | No firewall integration | Existing platform support |
| OpenWrt | Slim ZTNET router component | The router keeps its own fw4 configuration | Optional Headquarter and Proton Pack, subject to the router's resources |

Android permits one active VPN service per user. ZTNET Full hosts the shared firewall inside its VPN service so the private network and firewall can operate together. Switching to a standalone VPN application replaces the active VPN.

## Migration

Linux upgrades preserve the saved ZTNET rules and remove ZTNET's retired enforcement table. The Linux integration uses the Palladium socket and leaves service installation and authorization to the administrator. Android builds use one application identity and share their settings across variants. Windows implementation awaits the owner.
