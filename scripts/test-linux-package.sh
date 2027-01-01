#!/usr/bin/env bash
# Installs the `ztnet` package in a clean Debian or Ubuntu container and runs `ztnet setup` with a
# stand-in `tailscale` package and the given Headquarter agent package (#27):
#
# - the package brings the desktop socket and ztnet group without installing a firewall;
# - without --hub nothing of Headquarter is installed;
# - an agent package that does not match the pin is refused;
# - concurrent setup with --hub installs, configures and enrolls the agent once against a
#   stand-in hub, while network-only setup bypasses the agent lock;
# - the device policy offers `logs.journal` and `net.tailnet`;
# - an optional second fixture package upgrades the agent without changing its enrollment or Palladium access.
# - setup checks the service is active when a systemd start command succeeds.
#
#   scripts/test-linux-package.sh <headquarter-agent.deb> <ztnet-firewalld> [image] [upgrade-fixture.deb]
#
# The helper is a build for this machine's architecture. The image defaults to debian:trixie.
# Needs Docker. The container reads the agent's version and SHA-256 into a test pin and builds the
# ZTNET package with it. The container does not start systemd services.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if [[ "${1-}" != --inside ]]; then
  agent=${1-}
  helper=${2-}
  image=${3:-debian:trixie}
  upgrade=${4-}
  [[ -f "$agent" && -f "$helper" && ( -z $upgrade || -f $upgrade ) ]] || {
    echo "Usage: $0 <headquarter-agent.deb> <ztnet-firewalld> [image] [upgrade-fixture.deb]" >&2
    exit 2
  }
  agent=$(realpath "$agent")
  helper=$(realpath "$helper")
  upgrade_mount=()
  if [[ -n $upgrade ]]; then
    upgrade_mount=(-v "$(realpath "$upgrade"):/agent-upgrade.deb:ro")
    upgrade=/agent-upgrade.deb
  fi
  # Host networking and the proxy variables, so apt works behind a proxy too.
  exec docker run --rm --network host \
    -e http_proxy="${http_proxy:-${HTTP_PROXY-}}" -e https_proxy="${https_proxy:-${HTTPS_PROXY-}}" \
    -v "$ROOT:/src:ro" -v "$agent:/agent.deb:ro" -v "$helper:/ztnet-firewalld:ro" \
    "${upgrade_mount[@]}" "$image" \
    bash /src/scripts/test-linux-package.sh --inside /agent.deb /ztnet-firewalld "$upgrade"
fi

agent=$2
helper=$3
upgrade=${4-}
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
[[ "$(dpkg-deb --field "$package" Depends)" != *nftables* ]] || die "ZTNET still depends on nftables"
! installed headquarter-agent || die "installing ztnet installed the agent"
check "the package installs beside Tailscale without a firewall or Headquarter dependency"

hook=/usr/lib/NetworkManager/dispatcher.d/90-ztnet-trusted
[[ -x "$hook" ]] || die "the trusted network hook is missing"
installed openssl || die "installing ztnet did not bring openssl"
grep -q "Pause At Home: on" <<< "$(ztnet trusted)" || die "ztnet trusted does not list"
"$hook" wlan0 up || die "the trusted network hook failed with no trusted network"
check "the trusted network hook is installed and runs"

getent group ztnet >/dev/null || die "the ztnet group was not created"
for unit in ztnet-desktop.socket ztnet-desktop@.service; do
  [[ -f /usr/lib/systemd/system/$unit ]] || die "$unit is missing"
done
grep -q "cannot reach tailscaled" <<< "$(/usr/libexec/ztnet/ztnet-device desktop <<< '{"op":"state"}')" ||
  die "the desktop app's connection does not answer"
[[ ! -e /usr/lib/systemd/system/ztnet-firewalld.service ]] || die "a ZTNET firewall unit is installed"
[[ ! -e /usr/libexec/ztnet/ztnet-firewalld ]] || die "a ZTNET firewall binary is installed"
if ztnet firewall help > /dev/null 2>&1; then die "a ZTNET firewall command is still available"; fi
if ztnet backup /tmp/backup 2>error; then
  die "ztnet backup worked without tailscaled"
fi
grep -q "cannot reach tailscaled" error || die "unexpected error: $(cat error)"
[[ ! -e /tmp/backup ]] || die "a failed backup left a file behind"
check "the desktop service works and ZTNET ships no firewall command or unit"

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

installed_pin=/usr/share/ztnet/headquarter-agent.pin
cp "$installed_pin" release.pin
printf 'version=\n' > "$installed_pin"
printf 'unused-token\n' > unused-token
if ztnet setup --auth-key-file auth-key --hub 127.0.0.1:1 --enroll-token-file unused-token 2>error; then
  die "setup accepted an empty release pin"
fi
grep -q "names no Headquarter agent release" error || die "unexpected error: $(cat error)"
printf 'version=%s\nsha256_%s=invalid\n' "$version" "$arch" > "$installed_pin"
if ztnet setup --auth-key-file auth-key --hub 127.0.0.1:1 --enroll-token-file unused-token 2>error; then
  die "setup accepted an invalid checksum"
fi
grep -q "no Headquarter agent for $arch" error || die "unexpected error: $(cat error)"
ztnet setup --auth-key-file auth-key > network-only
grep -q "joined the network" network-only || die "the network setup depends on the agent pin"
! installed headquarter-agent || die "setup with invalid release metadata installed an agent"
cp release.pin "$installed_pin"
check "a missing or invalid agent pin leaves network-only setup available"

printf 'version=%s\nsha256_%s=%s\n' "99.$version" "$arch" \
  "$(sha256sum agent.deb | cut -d' ' -f1)" > "$installed_pin"
if ztnet setup --auth-key-file auth-key --hub 127.0.0.1:1 --enroll-token-file unused-token \
  --agent-package agent.deb 2>error; then
  die "setup accepted a release/package version mismatch"
fi
grep -q "package metadata does not match" error || die "unexpected error: $(cat error)"
! installed headquarter-agent || die "the incompatible agent was installed"
cp release.pin "$installed_pin"
check "a version mismatch is refused even when the package checksum matches"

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
python3 -I /src/scripts/test-linux-hub.py --read-only -- "$port" hub.crt hub.key "$pin" enroll.json 2>hub.log &
hub=$!
trap 'kill "$hub" 2>/dev/null || true' EXIT
for _ in $(seq 50); do
  (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null && break
  sleep 0.1
done
# Let both network setups finish while the agent lock is held.
exec 8>> /run/ztnet-headquarter-setup.lock
flock 8
setup_pids=()
for attempt in 1 2; do
  timeout 240 ztnet setup --auth-key-file auth-key --hub "127.0.0.1:$port" --enroll-token-file - \
    --agent-package agent.deb < token > "setup-$attempt" 2>&1 8>&- &
  setup_pids+=("$!")
done
for _ in $(seq 50); do
  if grep -q "joined the network" setup-1 && grep -q "joined the network" setup-2 &&
    [[ "$(stat -c '%a %U' /run/ztnet-headquarter-setup.lock)" == "600 root" ]]; then
    break
  fi
  sleep 0.1
done
if ! grep -q "joined the network" setup-1 || ! grep -q "joined the network" setup-2; then
  die "the concurrent setups did not reach the agent lock"
fi
[[ "$(stat -c '%a %U' /run/ztnet-headquarter-setup.lock)" == "600 root" ]] ||
  die "the agent setup lock is not private to root"
timeout 10 ztnet setup --auth-key-file auth-key 8>&- > network-only ||
  die "the agent lock blocked network-only setup"
! installed headquarter-agent || die "setup installed the agent while its lock was held"
flock --unlock 8
exec 8>&-
for pid in "${setup_pids[@]}"; do
  wait "$pid" || die "concurrent setup failed: $(cat setup-1 setup-2 hub.log)"
done
[[ "$(grep -c "already enrolled" < <(cat setup-1 setup-2))" == 1 ]] ||
  die "one concurrent setup should keep the existing enrollment: $(cat setup-1 setup-2)"
[[ "$(grep -cFx "hub: enrollment request" hub.log)" == 1 ]] ||
  die "expected a single enrollment request: $(cat hub.log)"
check "concurrent fresh setups enroll once, and the agent lock is ignored by network-only setup"
[[ "$(dpkg-query --show --showformat='${Version}' headquarter-agent)" == "$version" ]] ||
  die "the agent is not installed"
[[ "$(stat -c '%a %U %G' /etc/headquarter-agent/config.json)" == "640 root headquarter-agent" ]] ||
  die "the agent config has the wrong owner or mode"
grep -q "\"hub\": \"127.0.0.1:$port\"" /etc/headquarter-agent/config.json || die "the config names no hub"
agent_state=/var/lib/headquarter-agent
[[ "$(stat -c %U "$agent_state/state.json")" == headquarter-agent ]] ||
  die "the agent is not enrolled as its own user"
python3 -I - "$agent_state/state.json" <<'PYTHON' || die "the agent did not keep the read-only enrollment"
import json, sys
with open(sys.argv[1]) as state:
    sys.exit(0 if json.load(state).get("read_only") is True else 1)
PYTHON
state_before=$(sha256sum < "$agent_state/state.json")
expected_status=$(runuser -u headquarter-agent -- headquarter-agent status)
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

mkdir -p no-download
printf '#!/bin/sh\ntouch "%s/download-attempted"\nexit 1\n' "$work" > no-download/curl
chmod 0755 no-download/curl
PATH="$work/no-download:$PATH" ztnet setup --auth-key-file auth-key \
  --hub "127.0.0.1:$port" --enroll-token-file token > again
grep -q "reusing the installed Headquarter agent" again || die "a second setup did not reuse the agent"
grep -q "already enrolled" again || die "a second setup enrolled again"
[[ ! -e download-attempted ]] || die "a second setup tried to download the agent"
[[ "$(sha256sum < "$agent_state/state.json")" == "$state_before" ]] ||
  die "a second setup changed the read-only enrollment"
check "a second setup reuses the installed pinned agent and keeps its enrollment"

if ztnet setup --auth-key-file auth-key --hub "127.0.0.1:$port" --enroll-token-file unused-token \
  --agent-package tampered.deb 2>error; then
  die "an existing installation bypassed verification of an explicit package"
fi
grep -q "does not match the pinned release" error || die "unexpected error: $(cat error)"
check "an explicit package is verified even when the pinned version is installed"

custom_state=/var/lib/headquarter-agent-custom
agent_config=/etc/headquarter-agent/config.json
mv "$agent_state" "$custom_state"
printf '{ "hub": "127.0.0.1:%s", "state": "%s" }\n' "$port" "$custom_state" > "$agent_config"
PATH="$work/no-download:$PATH" ztnet setup --auth-key-file auth-key \
  --hub "127.0.0.1:$port" --enroll-token-file unused-token > custom
grep -q "already enrolled" custom || die "setup did not recognize the custom state directory"
[[ "$(runuser -u headquarter-agent -- headquarter-agent status)" == "$expected_status" ]] ||
  die "setup altered the existing enrollment"
check "a customized standalone enrollment is reused"

mv "$custom_state/state.json" "$custom_state/saved-state.json"
printf 'invalid\n' > "$custom_state/state.json"
chown headquarter-agent:headquarter-agent "$custom_state/state.json"
if ztnet setup --auth-key-file auth-key --hub "127.0.0.1:$port" --enroll-token-file unused-token \
  > broken 2>error; then
  die "setup accepted a broken enrollment state"
fi
grep -q "cannot read the Headquarter agent enrollment" error || die "unexpected error: $(cat error)"
! grep -q "already enrolled" broken || die "setup reported a broken enrollment as reusable"
mv "$custom_state/saved-state.json" "$custom_state/state.json"
[[ "$(runuser -u headquarter-agent -- headquarter-agent status)" == "$expected_status" ]] ||
  die "setup altered the key after a status failure"
check "a broken enrollment is reported without trying to reenroll"

if [[ -n $upgrade ]]; then
  upgrade_version=$(dpkg-deb --field "$upgrade" Version)
  [[ $(dpkg-deb --field "$upgrade" Architecture) == "$arch" ]] ||
    die "the upgrade fixture is not for $arch"
  dpkg --compare-versions "$upgrade_version" gt "$version" ||
    die "the second fixture is not newer than the first"
  printf 'version=%s\nsha256_%s=%s\n' "$upgrade_version" "$arch" "$(sha256sum "$upgrade" | cut -d' ' -f1)" \
    > "$installed_pin"

  # Simulate the access files of a machine with Palladium installed. Never grant
  # extra group membership when installing or upgrading an ordinary agent.
  groupadd --system palladium
  mkdir -m 0750 /etc/palladium
  grants=/etc/palladium/firewall-grants.json
  printf '{"version":1,"principals":[]}\n' > "$grants"
  config_before=$(sha256sum "$agent_config")
  config_mode_before=$(stat -c '%a %U %G' "$agent_config")
  grants_before=$(sha256sum "$grants")
  ztnet setup --auth-key-file auth-key --hub "127.0.0.1:$port" --enroll-token-file unused-token \
    --agent-package "$upgrade" > upgraded
  grep -q "already enrolled" upgraded || die "the upgrade did not reuse the existing enrollment"
  [[ "$(dpkg-query --show --showformat='${Version}' headquarter-agent)" == "$upgrade_version" ]] ||
    die "the agent package was not upgraded"
  [[ "$(runuser -u headquarter-agent -- headquarter-agent status)" == "$expected_status" ]] ||
    die "the upgrade changed the enrollment"
  [[ "$(sha256sum "$agent_config")" == "$config_before" ]] || die "the upgrade changed the agent configuration"
  python3 -I - "$agent_config" <<'PYTHON' || die "the upgrade enabled a Palladium socket without consent"
import json, sys
with open(sys.argv[1]) as config:
    sys.exit(any(key.startswith("palladium_") and value is not None
                 for key, value in json.load(config).items()))
PYTHON
  [[ "$(stat -c '%a %U %G' "$agent_config")" == "$config_mode_before" ]] ||
    die "the upgrade changed agent configuration permissions"
  [[ "$(sha256sum < "$custom_state/state.json")" == "$state_before" ]] ||
    die "the upgrade changed the read-only enrollment"
  [[ "$(sha256sum "$grants")" == "$grants_before" ]] || die "the upgrade changed Palladium grants"
  if id -nG headquarter-agent | tr ' ' '\n' | grep -Fxq palladium; then
    die "the upgrade added the agent to the Palladium group"
  fi
  [[ "$(grep -cFx "hub: enrollment request" hub.log)" == 1 ]] || die "the upgrade attempted to enroll again"
  check "the newer fixture preserves read-only enrollment, configuration and Palladium access"
fi

mkdir -p /run/systemd
mkdir fake-systemd /run/systemd/system
cat > fake-systemd/systemctl <<'STUB'
#!/bin/sh
case "$*" in
  'enable --now headquarter-agent.service') touch service-start-requested ;;
  'is-active --quiet headquarter-agent.service')
    rm service-start-requested && [ "$ZTNET_TEST_AGENT_ACTIVE" = yes ]
    ;;
  *) exit 2 ;;
esac
STUB
chmod 0755 fake-systemd/systemctl
if ZTNET_TEST_AGENT_ACTIVE=no PATH="$work/fake-systemd:$work/no-download:$PATH" \
  ztnet setup --auth-key-file auth-key --hub "127.0.0.1:$port" --enroll-token-file unused-token \
  > inactive 2>error; then
  die "setup reported success when the Headquarter service was skipped"
fi
grep -q "systemctl status headquarter-agent.service" error || die "unexpected error: $(cat error)"
ZTNET_TEST_AGENT_ACTIVE=yes PATH="$work/fake-systemd:$work/no-download:$PATH" \
  ztnet setup --auth-key-file auth-key --hub "127.0.0.1:$port" --enroll-token-file unused-token \
  > active
rmdir /run/systemd/system
[[ "$(runuser -u headquarter-agent -- headquarter-agent status)" == "$expected_status" ]] ||
  die "the service check changed the enrollment"
[[ "$(grep -cFx "hub: enrollment request" hub.log)" == 1 ]] || die "the service check enrolled again"
check "setup checks whether systemd started the Headquarter service and keeps enrollment"

apt-get purge -qq --yes ztnet >/dev/null
! installed ztnet || die "ztnet is still installed"
[[ ! -e /usr/libexec/ztnet/ztnet-device && ! -e /etc/ztnet ]] || die "purge left ZTNET files behind"
[[ ! -e "$hook" && ! -e /var/lib/ztnet ]] || die "purge left trusted network files behind"
check "purge removes the desktop network helper"
