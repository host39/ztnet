#!/usr/bin/env bash
# Check the network-only variants and app updates on a disposable emulator.
set -euo pipefail

plain=${1:?usage: $0 plain.apk headquarter.apk full.apk}
headquarter=${2:?provide a Headquarter apk}
full=${3:?provide a Full apk}
pkg=io.github.host39.ztnet
activity=$pkg/com.tailscale.ipn.MainActivity
if [[ -n ${ANDROID_HOME:-} ]]; then export PATH="$ANDROID_HOME/platform-tools:$PATH"; fi

fail() { echo "FAIL: $*" >&2; exit 1; }

matches() {
  adb shell uiautomator dump /data/local/tmp/ztnet-variant.xml >/dev/null 2>&1 || return 1
  adb exec-out cat /data/local/tmp/ztnet-variant.xml | python3 -c '
import re
import sys
import xml.etree.ElementTree as ET

text = sys.argv[1]
root = ET.fromstring(sys.stdin.read())
for node in root.iter("node"):
    labels = (node.get("text", ""), node.get("content-desc", ""))
    if any(label == text or label.startswith((text + ", ", text + "\n")) for label in labels):
        left, top, right, bottom = map(int, re.findall(r"\d+", node.get("bounds")))
        print((left + right) // 2, (top + bottom) // 2)
        sys.exit()
sys.exit(1)
' "$1"
}

locate() {
  for _ in $(seq 15); do
    if matches "$1"; then return 0; fi
    sleep 1
  done
  return 1
}

tap() {
  local point x y
  point=$(locate "$1") || fail "Missing control: $1"
  read -r x y <<< "$point"
  adb shell input tap "$x" "$y"
}

launch() {
  adb shell input keyevent KEYCODE_WAKEUP
  adb shell wm dismiss-keyguard
  adb shell am start -W -n "$activity" >/dev/null
  locate "Join A Network" >/dev/null || fail "Join screen did not load"
}

shows_after_scroll() {
  local label=$1 width height
  read -r width height < <(adb shell wm size | tr -d '\r' | tail -1 | sed -E 's/.*: ([0-9]+)x([0-9]+)/\1 \2/')
  for _ in $(seq 8); do
    if matches "$label" >/dev/null; then return 0; fi
    adb shell input swipe "$((width / 2))" "$((height * 3 / 4))" \
      "$((width / 2))" "$((height / 3))" 400
  done
  fail "Missing control after scrolling: $label"
}

keeps_settings() {
  local prefs
  prefs=$(adb shell run-as "$pkg" cat shared_prefs/ztnet-ui.xml)
  grep -q 'name="hide-hints" value="true"' <<< "$prefs" || fail "Hide Hints was lost during an update"
}

backup() {
  local output
  output=$(adb shell content call --uri "content://$pkg.firewall" --method backup | tr -d '\r')
  [[ $output == *result=* ]] || fail "Backup command failed: $output"
  output=${output#*result=}
  printf '%s\n' "${output%\}]}"
}

network_commands() {
  local output method
  output=$(adb shell content call --uri "content://$pkg.firewall" --method trusted)
  [[ $output == *result=* && $output == *'"networks"'* ]] || fail "Trusted-network status command failed: $output"
  output=$(backup)
  jq -e '.format == "ztnet-backup" and .firewall_unavailable and .firewall.apps == []' <<< "$output" >/dev/null ||
    fail "Network-only backup does not mark its empty rule list as unavailable: $output"
  for method in status rules set-rules activity; do
    output=$(adb shell content call --uri "content://$pkg.firewall" --method "$method")
    [[ $output == *"error=unknown method $method"* ]] || fail "Network-only provider accepted $method: $output"
  done
}

[[ $(adb shell getprop ro.kernel.qemu | tr -d '\r') == 1 ]] || fail "Use a disposable emulator"
adb install -r -g "$plain" >/dev/null
adb shell pm clear "$pkg" >/dev/null
launch
if matches "Use Only The Firewall" >/dev/null; then fail "Plain exposes firewall-only mode"; fi
network_commands
tap "Settings"
shows_after_scroll "Hide Hints"
tap "Hide Hints"
for _ in $(seq 8); do
  if adb shell run-as "$pkg" cat shared_prefs/ztnet-ui.xml 2>/dev/null | grep 'name="hide-hints" value="true"' >/dev/null; then break; fi
  sleep 1
done
keeps_settings

adb install -r -g "$headquarter" >/dev/null
launch
if matches "Use Only The Firewall" >/dev/null; then fail "Headquarter exposes firewall-only mode"; fi
keeps_settings
network_commands

adb install -r -g "$full" >/dev/null
launch
shows_after_scroll "Use Only The Firewall"
keeps_settings
rules='{"apps":[{"app":"com.example.limited","mode":"limit","sites":["192.168.10.0/24","fd12::/64","example.com"]},{"app":"com.example.blocked","mode":"block"}]}'
saved=$(adb shell "content call --uri content://$pkg.firewall --method set-rules --arg '$rules'") ||
  fail "Full could not save the test policy: $saved"
[[ $saved == *result=* ]] || fail "Full rejected the test policy: $saved"
before=$(backup | jq -cS 'del(.created)')
jq -e --argjson rules "$rules" \
  '.firewall.apps | sort_by(.app) == ($rules.apps | sort_by(.app))' <<< "$before" >/dev/null ||
  fail "Full did not back up all application modes and destinations"

adb install -r -g "$plain" >/dev/null
launch
keeps_settings
if matches "Use Only The Firewall" >/dev/null; then fail "Plain retained the Full firewall interface"; fi
network_commands
plain_backup=$(backup | jq -c .)
adb install -r -g "$headquarter" >/dev/null
launch
keeps_settings
network_commands
headquarter_backup=$(backup | jq -c .)
adb install -r -g "$full" >/dev/null
launch
keeps_settings
after=$(backup | jq -cS 'del(.created)')
[[ $before == "$after" ]] || fail "Switching variants changed Full's saved configuration"
before_policy=$(jq -cS '.firewall' <<< "$before")
for network_backup in "$plain_backup" "$headquarter_backup"; do
  escaped_backup=${network_backup//\'/\'\\\'\'}
  adb shell "content call --uri content://$pkg.firewall --method restore --arg '$escaped_backup'" |
    grep 'result=' >/dev/null || fail "Full refused a backup made by a network-only variant"
  [[ $(backup | jq -cS '.firewall') == "$before_policy" ]] ||
    fail "Restoring a network-only backup erased or changed Full's saved policy"
done
adb uninstall "$pkg" >/dev/null
echo "Android variant upgrade smoke test passed."
