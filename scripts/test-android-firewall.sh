#!/usr/bin/env bash
# Smoke test of the Android firewall (#33) on a running emulator or a phone with adb: installs the
# APK, grants VPN consent, sets rules through the adb control path, starts the VPN in
# firewall-only mode without a tailnet, and checks that traffic passes the filter and the
# forwarder and that rules survive the app being killed.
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
  adb logcat -d -s GoLog:* Firewall:* IPNService:* 2>/dev/null | tail -60 >&2 || true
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

echo "Installing $apk"
adb install -r -g "$apk" > /dev/null
adb shell appops set "$pkg" ACTIVATE_VPN allow
# Exempts the app from background limits on starting the VPN's foreground service.
adb shell cmd deviceidle whitelist "+$pkg" > /dev/null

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

# The shell is not an app, so the rules allow it; its traffic still passes the filter, DNS goes
# to the underlying resolver and the connection leaves through the forwarder's protected socket.
reply=""
for _ in $(seq 5); do
  reply=$(adb shell "printf 'HEAD / HTTP/1.0\r\nHost: example.com\r\n\r\n' | toybox nc -w 10 example.com 80" 2> /dev/null | tr -d '\r' | head -1 || true)
  [[ $reply == HTTP/* ]] && break
  sleep 3
done
[[ $reply == HTTP/* ]] || fail "no HTTP answer through the firewall-only VPN"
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
echo "Android firewall smoke test passed"
