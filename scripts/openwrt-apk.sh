#!/usr/bin/env bash
# Builds the router package (#15, ADR-005): one apk-tools 3 package for OpenWrt 25.12 holding the
# slim tailscaled (scripts/openwrt-tailscaled.sh) with `tailscale` linked to it, the `ztnet`
# command, the procd init script, the UCI config, the sysupgrade keep.d entry, the Headquarter
# agent pin (apps/openwrt/headquarter-agent.pin) and the package lists OpenWrt's default_postinst
# and sysupgrade read. File times follow SOURCE_DATE_EPOCH, the time of the current commit by
# default.
#
#   scripts/openwrt-apk.sh <version> <OpenWrt package architecture> <tailscaled> <output>
#
# Prints the package's path. Unsigned: it installs with --allow-untrusted until the signed feed
# exists. Needs Docker: apk-tools 3 with mkpkg runs from a pinned Alpine image, because OpenWrt's
# own apk has no mkpkg.
set -euo pipefail

version=${1-}
arch=${2-}
binary=${3-}
output=${4-}
if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ||
  ! "$arch" =~ ^(x86_64|aarch64_[a-z0-9-]+|arm_cortex-a[a-z0-9_-]+|mipsel_24kc|mipsel_74kc|mips_24kc)$ ||
  ! -f "$binary" || -z "$output" ]]; then
  echo "Usage: $0 <version> <OpenWrt package architecture> <tailscaled> <output>" >&2
  exit 2
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
files="$ROOT/apps/openwrt/files"
epoch=${SOURCE_DATE_EPOCH:-$(git -C "$ROOT" log -1 --format=%ct)}
# apk-tools 3.0.9 from Alpine 3.23, the same image Headquarter's agent package uses.
image=alpine@sha256:469c9ea410b9215eaee7976ba6c0639039b444be8e5d638f7abbada189971eb2
mkdir -p "$output"
output=$(realpath "$output")
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
chmod 0755 "$work"

tree="$work/tree"
install -D -m 0755 "$binary" "$tree/usr/sbin/tailscaled"
ln -s tailscaled "$tree/usr/sbin/tailscale"
install -D -m 0755 "$files/ztnet" "$tree/usr/sbin/ztnet"
install -D -m 0755 "$files/ztnet.init" "$tree/etc/init.d/ztnet"
install -D -m 0600 "$files/ztnet.config" "$tree/etc/config/ztnet"
install -D -m 0644 "$files/keep.d" "$tree/lib/upgrade/keep.d/ztnet"
install -D -m 0644 "$ROOT/apps/openwrt/headquarter-agent.pin" "$tree/usr/share/ztnet/headquarter-agent.pin"
lists="$tree/lib/apk/packages"
install -d -m 0755 "$lists"
(cd "$tree" && find . -type f -o -type l | sed 's|^\.||' | sort) > "$lists/ztnet.list"
echo /etc/config/ztnet > "$lists/ztnet.conffiles"
echo "/etc/config/ztnet $(sha256sum "$tree/etc/config/ztnet" | cut -d' ' -f1)" > "$lists/ztnet.conffiles_static"
chmod 0644 "$lists"/*

cat > "$work/build.sh" <<'BUILD'
set -eu
stage=/tmp/stage
cp -a /work/tree "$stage"
chown -R 0:0 "$stage"
find "$stage" -exec touch -h -d "@$EPOCH" {} +
SOURCE_DATE_EPOCH=$EPOCH apk mkpkg \
  --info name:ztnet --info "version:$VERSION-r1" --info "arch:$ARCH" \
  --info "description:ZTNET router component: the official Tailscale client, slimmed for OpenWrt" \
  --info "license:PolyForm-Noncommercial-1.0.0 AND BSD-3-Clause" --info origin:ztnet \
  --info url:https://github.com/host39/ztnet \
  --info "maintainer:host39 <https://github.com/host39/ztnet/issues>" \
  --info "depends:kmod-tun ca-bundle firewall4 dnsmasq jsonfilter" \
  --files "$stage" \
  --script post-install:/files/post-install \
  --script post-upgrade:/files/post-upgrade \
  --script pre-deinstall:/files/pre-deinstall \
  --output "/output/ztnet_${VERSION}_$ARCH.apk"
echo "/output/ztnet_${VERSION}_$ARCH.apk"
BUILD

docker run --rm --network none -e "OWNER=$(id -u):$(id -g)" -e "EPOCH=$epoch" \
  -e "VERSION=$version" -e "ARCH=$arch" -v "$work:/work" \
  -v "$files:/files:ro" -v "$output:/output" "$image" \
  sh -c 'sh /work/build.sh && chown "$OWNER" /output/*.apk' |
  sed "s|^/output|$output|"
