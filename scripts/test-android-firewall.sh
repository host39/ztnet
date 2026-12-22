#!/usr/bin/env bash
# Smoke test of the Android firewall (#33) on a running emulator or a phone with adb: installs the
# APK, grants VPN consent, sets rules through the adb control path, starts the VPN in
# firewall-only mode without a tailnet, and checks that traffic passes the filter and the
# forwarder and that rules survive the app being killed. Then backup and restore (#52): what a
# backup holds comes back after the app was uninstalled, and a refused file changes nothing.
#
#   scripts/test-android-firewall.sh <apk>
#
# The rule decisions themselves (blocked and limited apps, Wi-Fi and mobile data, Skip Exit Node)
# are covered by `go test ./libtailscale/firewall` in android/, which runs the filter and the
# forwarder end to end with stand-in apps.
set -euo pipefail

apk=${1:?usage: $0 <apk>}
pkg=io.github.host39.ztnet
[[ -n ${ANDROID_HOME:-} ]] && export PATH="$ANDROID_HOME/platform-tools:$PATH"

fail() {
  echo "FAIL: $*" >&2
  local pid
  pid=$(adb shell pidof "$pkg" 2> /dev/null | tr -d '\r' || true)
  if [[ -n $pid ]]; then
    adb logcat -d --pid="$pid" 2> /dev/null | grep -iE 'firewall|updateTUN|vpn|panic|error' | tail -80 >&2 || true
  fi
  adb logcat -d 2> /dev/null | grep -iE 'firewall|ztnet' | tail -40 >&2 || true
  exit 1
}

# call <method> [argument]: prints the result, or fails with the provider's error.
call() {
  local out
  if [[ $# -gt 1 ]]; then
    out=$(adb shell "content call --uri content://$pkg.firewall --method $1 --arg '$2'" | tr -d '\r')
  else
    out=$(adb shell "content call --uri content://$pkg.firewall --method $1" | tr -d '\r')
  fi
  case $out in
    *"result="*) out=${out#*result=}; printf '%s\n' "${out%\}]}" ;;
    *) printf '%s\n' "$out" >&2; return 1 ;;
  esac
}

field() { jq -r "$1" <<< "$2"; }

# A web server on this machine, which the emulator reaches at 10.0.2.2, so the test needs no
# internet. 10.0.2.0/24 is the emulator's own network, so the flow is LAN: it still passes the
# filter and leaves through the forwarder's protected socket.
port=8765
www=$(mktemp -d)
echo ztnet > "$www/index.html"
python3 -m http.server "$port" --bind 0.0.0.0 --directory "$www" > /dev/null 2>&1 &
server=$!
trap 'kill "$server" 2> /dev/null || true' EXIT
host=${ZTNET_TEST_HOST:-10.0.2.2}

# head_line: the first line of the test server's HTTP answer, or nothing.
head_line() {
  adb shell "printf 'HEAD / HTTP/1.0\r\n\r\n' | toybox nc -w 10 $host $port" 2> /dev/null | tr -d '\r' | head -1 || true
}

install() {
  adb install -r -g "$apk" > /dev/null
  adb shell appops set "$pkg" ACTIVATE_VPN allow
}

echo "Installing $apk"
install
# Exempts the app from background limits on starting the VPN's foreground service.
adb shell cmd deviceidle whitelist "+$pkg" > /dev/null

baseline=""
for _ in $(seq 10); do
  baseline=$(head_line)
  [[ $baseline == HTTP/* ]] && break
  sleep 3
done
if [[ $baseline != HTTP/* ]]; then
  echo "nc: $(adb shell 'toybox nc --help 2>&1 | head -2' | tr -d '\r')" >&2
  echo "raw: $(adb shell "printf 'HEAD / HTTP/1.0\r\n\r\n' | toybox nc -w 10 $host $port" 2>&1 | tr -d '\r' | head -3)" >&2
  fail "no HTTP answer from $host:$port even without the VPN"
fi
echo "ok: the device reaches the test server without the VPN ($baseline)"

status=$(call status) || fail "status"
[[ $(field .supported "$status") == true ]] || fail "not supported: $status"
[[ $(field .enabled "$status") == false ]] || fail "enabled without rules: $status"

rules='{"apps":[{"app":"org.example.blocked","mode":"block"},{"app":"org.example.limited","mode":"limit","sites":["example.com","192.0.2.0/24"],"networks":{"wifi":true,"mobile":false}}]}'
call set-rules "$rules" > /dev/null || fail "set-rules refused a valid document"
if call set-rules '{"apps":[{"app":"x.y","mode":"limit"}]}' 2> /dev/null; then
  fail "set-rules accepted a limit rule without sites"
fi
saved=$(call rules) || fail "rules"
[[ $(jq -c . <<< "$saved") == "$(jq -c . <<< "$rules")" ]] || fail "rules changed after a refused document: $saved"
echo "ok: rules validated and saved"

call start-vpn > /dev/null || fail "start-vpn"
for _ in $(seq 30); do
  status=$(call status) || true
  [[ $(field .mode "$status" 2> /dev/null) == firewall-only ]] && break
  sleep 2
done
[[ $(field .mode "$status") == firewall-only ]] || fail "the firewall-only VPN did not start: $status"
grep -q 'VPN' <<< "$(adb shell dumpsys connectivity)" || fail "no VPN network"
echo "ok: firewall-only VPN up without a tailnet: $status"

# The shell is not an app, so the rules allow it; its traffic still passes the filter and leaves
# through the forwarder's protected socket.
reply=""
for _ in $(seq 5); do
  reply=$(head_line)
  [[ $reply == HTTP/* ]] && break
  sleep 3
done
if [[ $reply != HTTP/* ]]; then
  echo "status: $(call status || true)" >&2
  echo "activity: $(call activity || true)" >&2
  fail "no HTTP answer through the firewall-only VPN"
fi
status=$(call status)
(( $(field .flows "$status") > 0 )) || fail "the connection did not pass the filter: $status"
echo "ok: traffic passes the filter and the forwarder ($reply)"

adb shell am force-stop "$pkg"
sleep 2
saved=$(call rules) || fail "rules after a restart"
[[ $(jq -c . <<< "$saved") == "$(jq -c . <<< "$rules")" ]] || fail "rules lost after a restart: $saved"
echo "ok: rules survive the app being killed"

call start-vpn > /dev/null || fail "start-vpn after a restart"
for _ in $(seq 30); do
  status=$(call status) || true
  [[ $(field .mode "$status" 2> /dev/null) == firewall-only ]] && break
  sleep 2
done
[[ $(field .mode "$status") == firewall-only ]] || fail "the VPN did not start again with the saved rules: $status"
call stop-vpn > /dev/null
echo "ok: the firewall starts again from the saved rules"

list='{"enabled":false,"home":"exit","networks":[{"name":"Home","ssid":"Example Wi-Fi","check":"192.168.1.1:443","pin":"sha256//47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU="}]}'
call set-trusted "$list" > /dev/null || fail "set-trusted"
backup=$(call backup) || fail "backup"
jq -e '.format == "ztnet-backup" and .platform == "android"' <<< "$backup" > /dev/null || fail "not a backup: $backup"
if grep -qi 'privkey\|nodekey' <<< "$backup"; then fail "the backup holds a key"; fi
adb uninstall "$pkg" > /dev/null
install
[[ $(jq -c .apps <<< "$(call rules)") == "[]" ]] || fail "rules survived the uninstall"
for change in '.version = 2' '.platform = "linux"' '.trusted.networks[0].pin = "x"'; do
  if call restore "$(jq -c "$change" <<< "$backup")" 2> /dev/null; then fail "restore accepted $change"; fi
done
if call restore "${backup:0:200}" 2> /dev/null; then fail "restore accepted a damaged file"; fi
[[ $(jq -c .apps <<< "$(call rules)") == "[]" ]] || fail "a refused file changed the rules"
preview=$(call restore-preview "$backup") || fail "restore-preview"
[[ $(jq '.current.firewall.apps | length' <<< "$preview") == 0 ]] || fail "unexpected preview: $preview"
call restore "$backup" > /dev/null || fail "restore"
again=$(call backup) || fail "backup after the restore"
[[ $(jq -cS 'del(.created)' <<< "$again") == "$(jq -cS 'del(.created)' <<< "$backup")" ]] ||
  fail "after a restore the configuration differs: $again"
[[ $(jq -c . <<< "$(call rules)") == "$(jq -c . <<< "$rules")" ]] || fail "the rules did not come back"
echo "ok: a backup brings the configuration back after a reinstall; a refused file changes nothing"
echo "Android firewall smoke test passed"
