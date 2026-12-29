#!/usr/bin/env bash
# Exercises the embedded legacy firewall from two installed app UIDs on a disposable emulator.
# Build the debug and peer emulator-fixture APKs from Palladium source before running this test.
set -euo pipefail

full=${1:?usage: $0 ztnet-full.apk emulator-fixture-debug.apk emulator-fixture-peer.apk}
fixture_apk=${2:?provide the locally built Palladium debug fixture APK}
peer_apk=${3:?provide the locally built Palladium peer fixture APK}
pkg=io.github.host39.ztnet
fixture=io.github.atb00ker.palladium.fixture
peer=$fixture.peer
public=198.51.100.41
lan=10.0.2.222
port=8765
if [[ -n ${ANDROID_HOME:-} ]]; then export PATH="$ANDROID_HOME/platform-tools:$PATH"; fi

fail() { echo "FAIL: $*" >&2; exit 1; }

call() {
  local reply command="content call --uri content://$pkg.firewall --method $1"
  if [[ $# -gt 1 ]]; then command+=" --arg '$2'"; fi
  reply=$(adb shell "$command" | tr -d '\r')
  [[ $reply == *result=* ]] || { echo "$reply" >&2; return 1; }
  reply=${reply#*result=}
  printf '%s\n' "${reply%\}]}"
}

package_uid() {
  adb shell cmd package list packages -U "$1" | tr -d '\r' |
    awk -v package="package:$1" '$1 == package { sub(/^uid:/, "", $2); print $2 }'
}

fixture_route() {
  local action=$1 uid=$2 address=$3
  # Never rewrite a probe going into a TUN. Only sockets leaving for the emulator host
  # can reach the echo server, both before the firewall and after its protected forwarder.
  adb shell iptables -w 5 -t nat "$action" OUTPUT -p tcp '!' -o 'tun+' -m owner --uid-owner "$uid" \
    -d "$address" --dport "$port" -j DNAT --to-destination "10.0.2.2:$port"
}

expect_probe() {
  local app=$1 address=$2 expected=$3 result
  result=$(adb shell am broadcast -n "$app/$fixture.TrafficProbe" --include-stopped-packages \
    --es address "$address" | tr -d '\r')
  grep -qx "Broadcast completed: result=$expected" <<< "$result" ||
    fail "$app connecting to $address expected probe result $expected: $result"
}

wait_mode() {
  local mode=$1 status=''
  for _ in $(seq 30); do
    status=$(call status) || true
    if jq -e --arg mode "$mode" '.mode == $mode' <<< "$status" >/dev/null; then return; fi
    sleep 1
  done
  fail "firewall did not reach $mode: $status"
}

[[ $(adb shell getprop ro.kernel.qemu | tr -d '\r') == 1 ]] || fail "use a disposable emulator"
[[ $(adb shell id -u | tr -d '\r') == 0 ]] || fail "reconnect the disposable emulator with adb root"
adb install -r -g "$full" >/dev/null
adb install -r "$fixture_apk" >/dev/null
adb install -r "$peer_apk" >/dev/null
adb shell pm clear "$pkg" >/dev/null
adb shell appops set "$pkg" ACTIVATE_VPN allow
adb shell cmd deviceidle whitelist "+$pkg" >/dev/null

zt_uid=$(package_uid "$pkg")
fixture_uid=$(package_uid "$fixture")
peer_uid=$(package_uid "$peer")
[[ $zt_uid =~ ^[0-9]+$ && $fixture_uid =~ ^[0-9]+$ && $peer_uid =~ ^[0-9]+$ ]] ||
  fail "could not identify all three app UIDs"
[[ $zt_uid != "$fixture_uid" && $zt_uid != "$peer_uid" && $fixture_uid != "$peer_uid" ]] ||
  fail "the probes and the VPN must have distinct UIDs"

python3 - "$port" <<'PYTHON' &
import socketserver
import sys

class Echo(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.sendall(self.request.recv(4096))

class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True

with Server(("127.0.0.1", int(sys.argv[1])), Echo) as server:
    server.serve_forever()
PYTHON
echo_pid=$!
cleanup() {
  call stop-vpn >/dev/null 2>&1 || true
  kill "$echo_pid" 2>/dev/null || true
  for uid in "$zt_uid" "$fixture_uid" "$peer_uid"; do
    for address in "$public" "$lan"; do
      fixture_route -D "$uid" "$address" >/dev/null 2>&1 || true
    done
  done
}
trap cleanup EXIT
for uid in "$zt_uid" "$fixture_uid" "$peer_uid"; do
  for address in "$public" "$lan"; do
    fixture_route -A "$uid" "$address"
  done
done

# Broadcast result 20 is a successful echo. 21 means the TCP exchange could not complete.
for app in "$fixture" "$peer"; do
  expect_probe "$app" "$public" 20
  expect_probe "$app" "$lan" 20
done
echo "ok: both installed app UIDs reach both probes with the firewall off"

rules=$(jq -cn --arg app "$fixture" '{apps: [{app: $app, mode: "block"}]}')
call set-rules "$rules" >/dev/null
for attempt in first reconnect; do
  call start-vpn >/dev/null
  wait_mode firewall-only
  expect_probe "$peer" "$public" 20
  expect_probe "$fixture" "$public" 21
  expect_probe "$peer" "$lan" 20
  expect_probe "$fixture" "$lan" 20
  echo "ok: $attempt legacy VPN blocks the app on public, and preserves LAN access"
  call stop-vpn >/dev/null
  wait_mode off
done
