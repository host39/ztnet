# The Firewall on Android

ZTNET Full uses the Palladium engine and Compose screens pinned in
[`apps/apk/palladium.pin`](../apps/apk/palladium.pin). The engine wraps the
same VPN device as Tailscale. Plain and Headquarter use upstream split
tunnelling, and an excluded app also leaves the private network.

## Rules and VPN

Full keeps the existing Android rules, rule backups, and blocked attempts
in the app's private no-backup directory. App rules, DNS names when visible,
network restrictions, and Skip Exit Node use Palladium's rule model. The
private network and the local network keep their normal routes.

Full can run the firewall while the Tailscale tunnel is down. Allowed
internet and LAN flows then use protected sockets on the physical network.
When the tunnel returns, private-network traffic goes through Tailscale.
The engine does not block DNS over TLS to learn names. Android Private DNS
and app-managed encrypted DNS keep their existing configuration. Use an
explicit IP address or CIDR when DNS answers are unavailable to the firewall.

Always-on VPN and Block Connections Without VPN remain Android settings.
ZTNET shows when another VPN takes over. Open the firewall again to request
the VPN slot back. [Android app behavior](android.md) covers the connection
controls and the actions other apps can send.

## Build and Verify

For Full, set `PALLADIUM_ANDROID_SOURCE` to a checkout at the revision in
`apps/apk/palladium.pin`. Build from `apps/apk` with Go 1.27.5 and
`TOOLCHAINDIR="$(go env GOROOT)" make ztnet-variant-debug ZTNET_VARIANT=full`. The same target accepts
`plain` and [`headquarter`](android.md#build-with-headquarter) without a Palladium source checkout. Supply the
same `VERSION_CODE_BASE` to compare or update between variants.

CI builds all three variants, lists their sizes, and checks that only Full
has the Palladium screens and native engine. Android 12 checks settings
across variant updates and exercises the optional Headquarter agent.
The Android 10 emulator uses Full without Headquarter to check its VPN, rules,
recovery, and backup controls.
