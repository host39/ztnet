#!/usr/bin/env bash
# Installs the `ztnet` package in a clean Debian or Ubuntu container and runs `ztnet setup` with a
# stand-in `tailscale` package and the given Headquarter agent package (#27):
#
# - the package brings the firewall helper (#32), its unit and the ztnet group, and `ztnet
#   firewall` reaches the helper's command line;
# - without --hub nothing of Headquarter is installed;
# - an agent package that does not match the pin is refused;
# - with --hub the agent is installed, configured and enrolled against a stand-in hub, and its
#   device policy offers `logs.journal` and `net.tailnet`.
#
#   scripts/test-linux-package.sh <headquarter-agent.deb> <ztnet-firewalld> [image]
#
# The helper is a build for this machine's architecture. The image defaults to debian:trixie.
# Needs Docker. The container reads the agent's version and SHA-256 into a test pin and builds the
# ztnet package with it. The helper itself is tested by scripts/test-firewall.sh; containers have
# no systemd, so the service is not started here.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if [[ "${1-}" != --inside ]]; then
  agent=${1-}
  helper=${2-}
  image=${3:-debian:trixie}
  [[ -f "$agent" && -f "$helper" ]] || {
    echo "Usage: $0 <headquarter-agent.deb> <ztnet-firewalld> [image]" >&2
    exit 2
  }
  agent=$(realpath "$agent")
  helper=$(realpath "$helper")
  # Host networking and the proxy variables, so apt works behind a proxy too.
  exec docker run --rm --network host \
    -e http_proxy="${http_proxy:-${HTTP_PROXY-}}" -e https_proxy="${https_proxy:-${HTTPS_PROXY-}}" \
    -v "$ROOT:/src:ro" -v "$agent:/agent.deb:ro" -v "$helper:/ztnet-firewalld:ro" "$image" \
    bash /src/scripts/test-linux-package.sh --inside /agent.deb /ztnet-firewalld
fi

agent=$2
helper=$3
export DEBIAN_FRONTEND=noninteractive
work=$(mktemp -d)
cd "$work"
check() {
  echo "ok: $1"
}
die() {
  echo "FAILED: $*" >&2
  exit 1
}
# dpkg also knows packages that are only suggested, so ask for the installed state.
installed() {
  [[ "$(dpkg-query --show --showformat='${db:Status-Status}' "$1" 2>/dev/null)" == installed ]]
}

apt-get update -qq
apt-get install -qq --yes --no-install-recommends python3 openssl >/dev/null

# A stand-in `tailscale` package: each call records its arguments, `tailscale up` the auth key it was
# given, and a `tailscaled` exists, as with the official package.
mkdir -p stub/DEBIAN stub/usr/bin stub/usr/sbin
cat > stub/DEBIAN/control <<'CONTROL'
Package: tailscale
Version: 1.106.7
Architecture: all
Maintainer: test <test@example.invalid>
Description: Stand-in for the official tailscale package
CONTROL
cat > stub/usr/bin/tailscale <<'STUB'
#!/bin/sh
printf '%s\n' "$*" >> /tmp/tailscale-args
for argument in "$@"; do
  case "$argument" in --auth-key=file:*) cat "${argument#--auth-key=file:}" > /tmp/tailscale-key ;; esac
done
STUB
printf '#!/bin/sh\nexit 0\n' > stub/usr/sbin/tailscaled
chmod 0755 stub/usr/bin/tailscale stub/usr/sbin/tailscaled
dpkg-deb --root-owner-group --build stub tailscale.deb >/dev/null

# A pin naming the given agent package, and the ztnet package built with it.
version=$(dpkg-deb --field "$agent" Version)
arch=$(dpkg --print-architecture)
[[ "$(dpkg-deb --field "$agent" Architecture)" == "$arch" ]] || die "the agent package is not for $arch"
printf 'version=%s\nsha256_%s=%s\n' "$version" "$arch" "$(sha256sum "$agent" | cut -d' ' -f1)" > pin
package=$(SOURCE_DATE_EPOCH=0 bash /src/scripts/linux-deb.sh 0.0.0 "$arch" "$helper" out "$work/pin")
[[ "$(dpkg-deb --field "$package" Architecture)" == "$arch" ]] || die "the package is not for $arch"
cp "$agent" agent.deb

apt-get install -qq --yes ./tailscale.deb "$package" >/dev/null
installed ztnet || die "ztnet is not installed"
installed nftables || die "installing ztnet did not bring nftables"
! installed headquarter-agent || die "installing ztnet installed the agent"
check "the package installs beside the tailscale package with nftables and leaves the agent out"

hook=/usr/lib/NetworkManager/dispatcher.d/90-ztnet-trusted
[[ -x "$hook" ]] || die "the trusted network hook is missing"
installed openssl || die "installing ztnet did not bring openssl"
grep -q "Pause On Trusted Networks: on" <<< "$(ztnet trusted)" || die "ztnet trusted does not list"
"$hook" wlan0 up || die "the trusted network hook failed with no trusted network"
check "the trusted network hook is installed and runs"

getent group ztnet >/dev/null || die "the ztnet group was not created"
for unit in ztnet-firewalld.service ztnet-desktop.socket ztnet-desktop@.service; do
  [[ -f /usr/lib/systemd/system/$unit ]] || die "$unit is missing"
done
grep -q "cannot reach tailscaled" <<< "$(/usr/libexec/ztnet/ztnet-firewalld desktop <<< '{"op":"state"}')" ||
  die "the desktop app's connection does not answer"
grep -q "Only These Sites" <<< "$(ztnet firewall help)" || die "ztnet firewall does not reach the helper"
if ztnet firewall daemon 2>error; then
  die "ztnet firewall started the daemon"
fi
grep -q "runs as the ztnet-firewalld service" error || die "unexpected error: $(cat error)"
if ztnet firewall status 2>error; then
  die "ztnet firewall status worked without a running helper"
fi
grep -q "cannot reach the firewall helper" error || die "unexpected error: $(cat error)"
if ztnet backup /tmp/backup 2>error; then
  die "ztnet backup worked without tailscaled"
fi
grep -q "cannot reach tailscaled" error || die "unexpected error: $(cat error)"
[[ ! -e /tmp/backup ]] || die "a failed backup left a file behind"
check "the firewall helper, its unit and the ztnet group are installed; ztnet firewall reaches the helper"

printf 'tskey-auth-test\n' > auth-key
ztnet setup --login-server https://headscale.example.lan --auth-key-file - < auth-key
grep -qx "up --auth-key=file:/tmp/[^ ]*/auth-key --login-server=https://headscale.example.lan" \
  /tmp/tailscale-args || die "unexpected tailscale arguments: $(cat /tmp/tailscale-args)"
grep -qx tskey-auth-test /tmp/tailscale-key || die "tailscale did not get the auth key"
grep -qx "set --exit-node-allow-lan-access=true" /tmp/tailscale-args ||
  die "setup left LAN access off: $(cat /tmp/tailscale-args)"
! installed headquarter-agent || die "setup without --hub installed the agent"
[[ ! -e /etc/headquarter-agent ]] || die "setup without --hub wrote agent config"
check "setup without --hub joins the network with LAN access on and installs nothing of Headquarter"

if ztnet setup --auth-key-file - --hub 127.0.0.1:1 < auth-key 2>error; then
  die "setup accepted --hub without a token"
fi
grep -q "go together" error || die "unexpected error: $(cat error)"
check "--hub without a token is refused"

cp agent.deb tampered.deb
printf 'x' >> tampered.deb
openssl genpkey -algorithm ed25519 -out hub.key 2>/dev/null
openssl req -new -x509 -key hub.key -out hub.crt -subj /CN=hub -days 1 2>/dev/null
encode() { basenc --base64url | tr -d '=\n'; }
pin=$(openssl pkey -in hub.key -pubout -outform DER | openssl dgst -sha256 -binary | encode)
printf 'hq1.%s.%s.%s\n' "$(head -c 9 /dev/urandom | encode)" "$(head -c 16 /dev/urandom | encode)" \
  "$pin" > token
if ztnet setup --auth-key-file auth-key --hub 127.0.0.1:1 --enroll-token-file - \
  --agent-package tampered.deb < token 2>error; then
  die "setup installed an agent package that does not match the pin"
fi
grep -q "does not match the pinned release" error || die "unexpected error: $(cat error)"
! installed headquarter-agent || die "the tampered agent was installed"
check "an agent package that does not match the pin is refused"

port=$((20000 + RANDOM % 20000))
python3 -I /src/scripts/test-linux-hub.py "$port" hub.crt hub.key "$pin" enroll.json 2>hub.log &
hub=$!
trap 'kill "$hub" 2>/dev/null || true' EXIT
for _ in $(seq 50); do
  (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null && break
  sleep 0.1
done
ztnet setup --auth-key-file auth-key --hub "127.0.0.1:$port" --enroll-token-file - \
  --agent-package agent.deb < token || die "setup with --hub failed; hub: $(cat hub.log)"
[[ "$(dpkg-query --show --showformat='${Version}' headquarter-agent)" == "$version" ]] ||
  die "the agent is not installed"
[[ "$(stat -c '%a %U %G' /etc/headquarter-agent/config.json)" == "640 root headquarter-agent" ]] ||
  die "the agent config has the wrong owner or mode"
grep -q "\"hub\": \"127.0.0.1:$port\"" /etc/headquarter-agent/config.json || die "the config names no hub"
[[ "$(stat -c %U /var/lib/headquarter-agent/state.json)" == headquarter-agent ]] ||
  die "the agent is not enrolled as its own user"
python3 -I - enroll.json <<'PYTHON' || die "the enrollment policy lacks a field"
import json, sys
policy = json.load(open(sys.argv[1]))["policy"]
for field in ("logs.journal", "net.tailnet"):
    if field not in policy["fields"]:
        sys.exit(f"{field} is not in the device policy: {policy}")
PYTHON
runuser -u headquarter-agent -- headquarter-agent sample > sample.json
python3 -I - sample.json <<'PYTHON' || die "sample reports a field as unavailable"
import json, sys
unavailable = json.load(open(sys.argv[1]))["unavailable"]
for field in ("logs.journal", "net.tailnet"):
    if field in unavailable:
        sys.exit(f"{field} is unavailable: {unavailable}")
PYTHON
check "setup with --hub installs, configures and enrolls the pinned agent; logs.journal and net.tailnet are offered"

ztnet setup --auth-key-file auth-key --hub "127.0.0.1:$port" --enroll-token-file token \
  --agent-package agent.deb > again
grep -q "already enrolled" again || die "a second setup enrolled again"
check "a second setup keeps the enrollment"

apt-get purge -qq --yes ztnet >/dev/null
! installed ztnet || die "ztnet is still installed"
[[ ! -e /usr/libexec/ztnet/ztnet-firewalld && ! -e /etc/ztnet ]] || die "purge left firewall files behind"
[[ ! -e "$hook" && ! -e /var/lib/ztnet ]] || die "purge left trusted network files behind"
check "purge removes the firewall helper and its rules"
