#!/usr/bin/env bash
# Builds the router's network component (#15, ADR-005): upstream tailscaled with the CLI built in,
# from the tailscale.com version apps/apk/ is synced to, with every upstream feature the router does
# not need left out through upstream's own ts_omit build tags. Log upload (logtail) and network
# flow logs (netlog) are among them, so this binary cannot send either.
#
#   scripts/openwrt-tailscaled.sh <OpenWrt package architecture> <output file>
#
# Prints the binary's size. Needs Go; GOTOOLCHAIN=auto fetches the version tailscale.com asks for.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
arch=${1-}
output=${2-}

# Upstream features the router keeps, from `go run ./cmd/featuretags --list`; everything else is
# omitted, size first (ADR-005). useroutes lets LAN devices reach other sites' subnets, ipnbus
# keeps `tailscale up` waiting for login, unixsocketidentity keeps LocalAPI writes to root.
FEATURES=osrouter,nattraversal,cli,advertiseroutes,useroutes,ipnbus,unixsocketidentity,bakedroots

goarm=
gomips=
case "$arch" in
  x86_64) goarch=amd64 ;;
  aarch64_*) goarch=arm64 ;;
  arm_cortex-a*) goarch=arm goarm=7 ;;
  mipsel_24kc | mipsel_74kc) goarch=mipsle gomips=softfloat ;;
  mips_24kc) goarch=mips gomips=softfloat ;;
  *) goarch= ;;
esac
if [[ -z "$goarch" || -z "$output" ]]; then
  echo "Usage: $0 <x86_64|aarch64_*|arm_cortex-a*|mipsel_24kc|mipsel_74kc|mips_24kc> <output file>" >&2
  exit 2
fi

version=$(sed -nE 's/^[[:space:]]*tailscale\.com (v[0-9.]+)$/\1/p' "$ROOT/apps/apk/go.mod")
[[ -n "$version" ]] || { echo "no tailscale.com version in apps/apk/go.mod" >&2; exit 1; }

export GOTOOLCHAIN=${GOTOOLCHAIN:-auto} GOFLAGS=-mod=mod
src=$(cd "$ROOT/apps/apk" && go mod download -json "tailscale.com@$version" | sed -nE 's/^[[:space:]]*"Dir": "(.*)",$/\1/p')
[[ -d "$src" ]] || { echo "tailscale.com@$version not downloaded" >&2; exit 1; }
tags=$(cd "$src" && GOOS='' GOARCH='' go run ./cmd/featuretags --min --add="$FEATURES")

mkdir -p "$(dirname "$output")"
output=$(realpath "$(dirname "$output")")/$(basename "$output")
short=${version#v}
(cd "$src" && CGO_ENABLED=0 GOOS=linux GOARCH=$goarch GOARM=$goarm GOMIPS=$gomips \
  go build -tags="$tags" -trimpath \
  -ldflags="-s -w -X tailscale.com/version.longStamp=$short-ztnet -X tailscale.com/version.shortStamp=$short" \
  -o "$output" ./cmd/tailscaled)
echo "$output $(stat -c %s "$output") bytes"
