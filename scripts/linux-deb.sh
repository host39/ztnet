#!/usr/bin/env bash
# Builds the ZTNET Linux package with its network command, desktop connection and
# optional Headquarter pin. File times follow SOURCE_DATE_EPOCH.
#
#   scripts/linux-deb.sh <version> <amd64|arm64> <device-helper> <output> [pin]
#
# The helper is a release build for that architecture (the musl targets, so one binary serves
# every supported Debian and Ubuntu release). The pin defaults to
# apps/linux/headquarter-agent.pin. Prints the package's path. Needs dpkg-deb.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
version=${1-}
arch=${2-}
helper=${3-}
output=${4-}
pin=${5:-$ROOT/apps/linux/headquarter-agent.pin}
if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ || ! "$arch" =~ ^(amd64|arm64)$ ||
  ! -f "$helper" || -z "$output" || ! -f "$pin" ]]; then
  echo "Usage: $0 <version> <amd64|arm64> <device-helper> <output> [pin]" >&2
  exit 2
fi

epoch=${SOURCE_DATE_EPOCH:-$(git -C "$ROOT" log -1 --format=%ct)}
mkdir -p "$output"
output=$(realpath "$output")
tree=$(mktemp -d)
trap 'rm -rf -- "$tree"' EXIT
chmod 0755 "$tree"

packaging="$ROOT/apps/linux/packaging"
install -D -m 0755 "$ROOT/apps/linux/ztnet" "$tree/usr/bin/ztnet"
install -D -m 0755 "$helper" "$tree/usr/libexec/ztnet/ztnet-device"
for unit in ztnet-desktop.socket ztnet-desktop@.service; do
  install -D -m 0644 "$packaging/$unit" "$tree/usr/lib/systemd/system/$unit"
done
install -D -m 0644 "$pin" "$tree/usr/share/ztnet/headquarter-agent.pin"
install -D -m 0755 "$packaging/90-ztnet-trusted" "$tree/usr/lib/NetworkManager/dispatcher.d/90-ztnet-trusted"
install -d -m 0755 "$tree/DEBIAN"
for script in postinst prerm postrm; do
  install -m 0755 "$packaging/$script" "$tree/DEBIAN/$script"
done
size=$(du -k -s --exclude=DEBIAN "$tree" | cut -f1)
cat > "$tree/DEBIAN/control" <<CONTROL
Package: ztnet
Version: $version
Architecture: $arch
Maintainer: host39 <https://github.com/host39/ztnet/issues>
Installed-Size: $size
Depends: tailscale, iproute2, passwd, openssl, curl
Suggests: headquarter-agent
Section: net
Priority: optional
Homepage: https://github.com/host39/ztnet
Description: Private home lab network on the official Tailscale client
 Joins this machine to hosted Tailscale or a Headscale server in one step with
 \`ztnet setup\`, and optionally installs and enrolls the Headquarter device
 agent release it names in the same step.
 On a trusted home network it pauses the network and resumes it on leaving.
CONTROL
chmod 0644 "$tree/DEBIAN/control"

find "$tree" -exec touch --no-dereference --date="@$epoch" {} +
deb="$output/ztnet_${version}_${arch}.deb"
dpkg-deb --root-owner-group -Zxz --build "$tree" "$deb" >/dev/null
echo "$deb"
