#!/usr/bin/env bash
# Shared UI helpers for the Android emulator tests. Callers set pkg and define fail.

dump_ui() {
  adb shell 'if test -e /data/local/tmp/ztnet-variant.xml; then rm /data/local/tmp/ztnet-variant.xml; fi' || return 1
  adb shell uiautomator dump /data/local/tmp/ztnet-variant.xml >/dev/null 2>&1 || return 1
  adb exec-out cat /data/local/tmp/ztnet-variant.xml 2>/dev/null
}

matches() {
  local tree
  tree=$(dump_ui) || return 1
  python3 -c '
import re
import sys
import xml.etree.ElementTree as ET

text, widget, attribute, state = sys.argv[1:]
root = ET.fromstring(sys.stdin.read())
parents = {child: parent for parent in root.iter("node") for child in parent}
for node in root.iter("node"):
    if widget and node.get("class") != widget:
        continue
    keys = (attribute,) if attribute else ("text", "content-desc")
    labels = (node.get(key, "") for key in keys)
    if any(label == text or (attribute != "text" and label.startswith((text + ", ", text + "\n")))
           for label in labels):
        while state and node is not None and node.get(state) != "true":
            node = parents.get(node)
        if node is None or (state and node.get("enabled") != "true"):
            continue
        left, top, right, bottom = map(int, re.findall(r"\d+", node.get("bounds")))
        print((left + right) // 2, (top + bottom) // 2)
        sys.exit()
sys.exit(1)
' "$1" "${2:-}" "${3:-}" "${4:-}" <<< "$tree"
}

locate() {
  for _ in $(seq 15); do
    if matches "$@"; then return 0; fi
    sleep 1
  done
  return 1
}

tap() {
  local point x y
  point=$(locate "$@") || fail "Missing control: $1"
  read -r x y <<< "$point"
  adb shell input tap "$x" "$y"
}

launch() {
  adb shell input keyevent KEYCODE_WAKEUP
  adb shell wm dismiss-keyguard
  adb shell am start -W -n "${pkg:?}/com.tailscale.ipn.MainActivity" >/dev/null
  locate "Join A Network" >/dev/null || fail "Join screen did not load"
}

shows_after_scroll() {
  local label=$1 width height
  read -r width height < <(adb shell wm size | tr -d '\r' | tail -1 | sed -E 's/.*: ([0-9]+)x([0-9]+)/\1 \2/')
  for _ in $(seq 8); do
    if matches "$@" >/dev/null; then return 0; fi
    adb shell input swipe "$((width / 2))" "$((height * 3 / 4))" \
      "$((width / 2))" "$((height / 3))" 400
  done
  fail "Missing control after scrolling: $label"
}

dismiss_keyboard() {
  local ime
  ime=$(adb shell dumpsys input_method)
  if [[ $ime == *mInputShown=true* ]]; then adb shell input keyevent KEYCODE_BACK; fi
}
