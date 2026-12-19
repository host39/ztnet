#!/usr/bin/env bash
# Builds the `ztnet` Linux package (#27): the setup command and the Headquarter agent pin. It
# depends on the official `tailscale` package and suggests `headquarter-agent`, so a plain install
# adds nothing of Headquarter. File times follow SOURCE_DATE_EPOCH, the time of the current commit
# by default, so the package rebuilds byte for byte.
#
#   scripts/linux-deb.sh <version> <output> [pin]
#
# The pin defaults to apps/linux/headquarter-agent.pin. Prints the package's path. Needs dpkg-deb.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
version=${1-}
output=${2-}
pin=${3:-$ROOT/apps/linux/headquarter-agent.pin}
if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ || -z "$output" || ! -f "$pin" ]]; then
  echo "Usage: $0 <version> <output> [pin]" >&2
  exit 2
fi

epoch=${SOURCE_DATE_EPOCH:-$(git -C "$ROOT" log -1 --format=%ct)}
mkdir -p "$output"
output=$(realpath "$output")
tree=$(mktemp -d)
trap 'rm -rf -- "$tree"' EXIT
chmod 0755 "$tree"

install -D -m 0755 "$ROOT/apps/linux/ztnet" "$tree/usr/bin/ztnet"
install -D -m 0644 "$pin" "$tree/usr/share/ztnet/headquarter-agent.pin"
install -d -m 0755 "$tree/DEBIAN"
size=$(du -k -s --exclude=DEBIAN "$tree" | cut -f1)
cat > "$tree/DEBIAN/control" <<CONTROL
Package: ztnet
Version: $version
Architecture: all
Maintainer: host39 <https://github.com/host39/ztnet/issues>
Installed-Size: $size
Depends: tailscale
Recommends: curl
Suggests: headquarter-agent
Section: net
Priority: optional
Homepage: https://github.com/host39/ztnet
Description: Private home lab network on the official Tailscale client
 Joins this machine to hosted Tailscale or a Headscale server in one step with
 \`ztnet setup\`, and optionally installs and enrolls the Headquarter device
 agent release it names in the same step.
CONTROL
chmod 0644 "$tree/DEBIAN/control"

find "$tree" -exec touch --no-dereference --date="@$epoch" {} +
deb="$output/ztnet_${version}_all.deb"
dpkg-deb --root-owner-group -Zxz --build "$tree" "$deb" >/dev/null
echo "$deb"
