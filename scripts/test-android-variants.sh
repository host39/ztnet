#!/usr/bin/env bash
# Check the network-only variants and app updates on a disposable emulator.
set -euo pipefail

plain=${1:?usage: $0 plain.apk headquarter.apk full.apk [headscale screenshot-dir]}
headquarter=${2:?provide a Headquarter apk}
full=${3:?provide a Full apk}
headscale=${4:-}
screens=${5:-}
pkg=io.github.host39.ztnet
activity=$pkg/com.tailscale.ipn.MainActivity
if [[ -n ${ANDROID_HOME:-} ]]; then export PATH="$ANDROID_HOME/platform-tools:$PATH"; fi

fail() { echo "FAIL: $*" >&2; exit 1; }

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
  adb shell am start -W -n "$activity" >/dev/null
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

keeps_settings() {
  local prefs
  prefs=$(adb shell run-as "$pkg" cat shared_prefs/ztnet-ui.xml)
  grep -q 'name="hide-hints" value="true"' <<< "$prefs" || fail "Hide Hints was lost during an update"
}

bundle_result() {
  local output=$1
  [[ $output == *result=* ]] || fail "Backup command failed: $output"
  output=${output#*result=}
  printf '%s\n' "${output%\}]}"
}

backup() {
  bundle_result "$(adb shell content call --uri "content://$pkg.firewall" --method backup | tr -d '\r')"
}

backup_call() {
  local method=$1 payload=$2
  payload=${payload//\'/\'\\\'\'}
  adb shell "content call --uri content://$pkg.firewall --method $method --arg '$payload'"
}

versioned_network_restore() {
  local original=$1 archive=$2 preview starting requested
  starting=$(jq -r '.network.accept_dns' <<< "$original")
  requested=$(jq -r '.network.accept_dns' <<< "$archive")
  [[ $starting != "$requested" ]] || fail "The fixture must exercise a DNS preference change"
  preview=$(bundle_result "$(backup_call restore-preview "$archive" | tr -d '\r')")
  jq -e '(.backup.firewall == null) and
    (.skipped | index("firewall rules: skipped in this ZTNET variant") != null)' \
    <<< "$preview" >/dev/null || fail "Network-only restore did not preview skipping the versioned policy"
  [[ $(backup | jq -r '.network.accept_dns') == "$starting" ]] ||
    fail "Network-only preview changed the DNS preference"
  backup_call restore "$archive" | grep 'result=' >/dev/null ||
    fail "Network-only restore refused the versioned policy"
  [[ $(backup | jq -r '.network.accept_dns') == "$requested" ]] ||
    fail "Network-only restore did not change the DNS preference"
  backup_call restore "$original" | grep 'result=' >/dev/null ||
    fail "Could not restore the variant's previous network preferences"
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
full_backup=$(backup)
before=$(jq -cS 'del(.created)' <<< "$full_backup")
jq -e --argjson rules "$rules" \
  '.firewall.apps | sort_by(.app) == ($rules.apps | sort_by(.app))' <<< "$before" >/dev/null ||
  fail "Full did not back up all application modes and destinations"

versioned=$(jq -c '.network.accept_dns |= not |
  .firewall = { version: 2, apps: [{ app: "com.example.replacement", mode: "block" }] }' <<< "$full_backup")

adb install -r -g "$plain" >/dev/null
launch
keeps_settings
if matches "Use Only The Firewall" >/dev/null; then fail "Plain retained the Full firewall interface"; fi
network_commands
plain_backup=$(backup | jq -c .)
versioned_network_restore "$plain_backup" "$versioned"
adb install -r -g "$headquarter" >/dev/null
launch
keeps_settings
network_commands
headquarter_backup=$(backup | jq -c .)
versioned_network_restore "$headquarter_backup" "$versioned"
adb install -r -g "$full" >/dev/null
launch
keeps_settings
after=$(backup | jq -cS 'del(.created)')
[[ $before == "$after" ]] || fail "Switching variants changed Full's saved configuration"
before_policy=$(jq -cS '.firewall' <<< "$before")
versioned_reply=$(backup_call restore "$versioned")
[[ $versioned_reply == *error=* ]] || fail "Full accepted an unsupported versioned firewall policy"
[[ $(backup | jq -cS 'del(.created)') == "$before" ]] ||
  fail "A refused versioned restore changed the Full configuration"
for network_backup in "$plain_backup" "$headquarter_backup"; do
  backup_call restore "$network_backup" |
    grep 'result=' >/dev/null || fail "Full refused a backup made by a network-only variant"
  [[ $(backup | jq -cS '.firewall') == "$before_policy" ]] ||
    fail "Restoring a network-only backup erased or changed Full's saved policy"
done
adb uninstall "$pkg" >/dev/null
echo "Android variant upgrade smoke test passed."

# Exercise member enrollment on a disposable control server. The emulator
# reaches the runner loopback.
if [[ -n $headscale ]]; then
  work=$(mktemp -d)
  hub_pid=
  cleanup() {
    if [[ -n $hub_pid ]]; then
      kill "$hub_pid" 2>/dev/null || true
      wait "$hub_pid" 2>/dev/null || true
    fi
    find "$work" -depth -delete
  }
  trap cleanup EXIT
  cat > "$work/headscale.yaml" << YAML
server_url: http://10.0.2.2:37641
listen_addr: 127.0.0.1:37641
metrics_listen_addr: 127.0.0.1:0
grpc_listen_addr: 127.0.0.1:0
noise:
  private_key_path: $work/noise.key
prefixes:
  v4: 100.64.0.0/10
  v6: fd7a:115c:a1e0::/48
  allocation: sequential
derp:
  server:
    enabled: true
    region_id: 999
    region_code: smoke
    region_name: Smoke
    stun_listen_addr: 127.0.0.1:37642
    private_key_path: $work/derp.key
    automatically_add_embedded_derp_region: true
    ipv4: 10.0.2.2
  urls: []
  paths: []
  auto_update_enabled: false
database:
  type: sqlite
  sqlite:
    path: $work/headscale.sqlite
dns:
  magic_dns: true
  base_domain: tailnet.example
  override_local_dns: false
policy:
  mode: file
  path: $work/policy.hujson
unix_socket: $work/headscale.sock
disable_check_updates: true
YAML
  cat > "$work/policy.hujson" <<'JSON'
{
  "groups": {"group:members": ["member@example.com"]},
  "acls": [{"action": "accept", "src": ["group:members"], "dst": ["autogroup:self:*"]}]
}
JSON
  hs() { "$headscale" --config "$work/headscale.yaml" "$@"; }
  "$headscale" --config "$work/headscale.yaml" serve > "$work/hub.log" 2>&1 &
  hub_pid=$!
  for _ in $(seq 30); do
    if curl --silent --fail --max-time 1 -o /dev/null http://127.0.0.1:37641/health; then break; fi
    kill -0 "$hub_pid" 2>/dev/null || fail "Headscale did not start"
    sleep 1
  done
  curl --silent --fail --max-time 1 -o /dev/null http://127.0.0.1:37641/health ||
    fail "Headscale was not ready"
  hs users create member --email member@example.com >/dev/null
  member_id=$(hs users list --output json | jq -er '.[] | select(.name == "member") | .id')
  token=$(hs preauthkeys create --user "$member_id" --expiration 5m | tail -n 1)
  [[ $token =~ ^[[:alnum:]_-]+$ ]] || fail "Headscale did not create an enrollment token"

  # The variant test uninstalled the app. A fresh install with -g grants the
  # runtime permissions needed to get past Android's post-join onboarding.
  adb install -r -g "$plain" >/dev/null
  adb shell appops set "$pkg" ACTIVATE_VPN allow
  launch
  if ! matches "Server Address" '' content-desc >/dev/null && matches "Self-Hosted" >/dev/null; then
    tap "Self-Hosted"
  fi
  if [[ -n $screens ]]; then
    mkdir -p "$screens"
    # Keep the form and accessibility tree before entering an enrollment token,
    # even when this build cannot find one of the inputs.
    dump_ui > "$screens/headscale-join.xml" || true
    adb exec-out screencap -p > "$screens/headscale-join.png"
  fi
  dismiss_keyboard() {
    local ime
    ime=$(adb shell dumpsys input_method)
    if [[ $ime == *mInputShown=true* ]]; then adb shell input keyevent KEYCODE_BACK; fi
  }
  shows_after_scroll "Server Address" '' content-desc
  tap "Server Address" '' content-desc
  fixture_url=http://10.0.2.2:37641
  adb shell input text "$fixture_url"
  dismiss_keyboard
  locate "$fixture_url" android.widget.EditText text >/dev/null ||
    fail "Plain did not show the disposable Headscale URL in the server field"
  shows_after_scroll "Invite Token" '' content-desc
  tap "Invite Token" '' content-desc
  adb shell input text "$token"
  unset token
  dismiss_keyboard
  shows_after_scroll "Join Network"
  tap "Join Network"
  if ! locate "Connected" >/dev/null; then
    # Keep diagnostics categorical. The app hierarchy and daemon logs can contain the token.
    if tree=$(dump_ui); then
      python3 -c '
import sys
import xml.etree.ElementTree as ET

root = ET.parse(sys.stdin).getroot()
nodes = list(root.iter("node"))
labels = [node.get("text", "") for node in nodes]
for label in ("Join Network", "Joining", "Connection request", "Waiting For Approval",
              "Connecting", "Not Joined", "Off", "Continue", "Storage",
              "We use storage in order to receive files with Taildrop.",
              "The server did not let this phone in.", "Enter the server address"):
    if any(text.startswith(label) for text in labels):
        print(f"Android enrollment state: {label}")
print("Android enrollment token field filled:",
      any(node.get("password") == "true" and bool(node.get("text")) for node in nodes))
for package in ("io.github.host39.ztnet", "com.android.vpndialogs",
                "com.android.permissioncontroller", "com.google.android.permissioncontroller",
                "com.android.systemui"):
    if any(node.get("package") == package for node in nodes):
        print(f"Android enrollment window: {package}")
' <<< "$tree" || true
    fi
    hs nodes list --output json | jq -r '"Registered fixture nodes: \(length)"' || true
    fail "Plain did not connect to Headscale"
  fi
  member_node() {
    hs nodes list --output json |
      jq -er 'if length == 1 and .[0].user.name == "member" and ((.[0].tags // []) | length == 0)
        then .[0] | [.id, (.ip_addresses[] | select(startswith("100."))),
          (.ip_addresses[] | select(contains(":")))] | @tsv else empty end'
  }
  registered=$(member_node) || fail "Headscale did not register one untagged member device"
  read -r node_id ipv4 ipv6 <<< "$registered"
  [[ -n $node_id && -n $ipv4 && -n $ipv6 ]] || fail "Headscale did not assign both member addresses"
  locate "$ipv4" >/dev/null || fail "Plain did not show its assigned IPv4 address"
  locate "$ipv6" >/dev/null || fail "Plain did not show its assigned IPv6 address"
  if [[ -n $screens ]]; then
    adb exec-out screencap -p > "$screens/headscale-connected.png"
    dump_ui > "$screens/headscale-connected.xml" || true
  fi
  tap "Copy My IPv6" '' content-desc clickable
  if [[ $(adb shell getprop ro.build.version.sdk | tr -d '\r') -lt 33 ]]; then
    locate "Copied" >/dev/null || fail "Plain did not acknowledge copying its IPv6 address"
  fi
  tap "ZTNET" '' content-desc checkable
  locate "Off" >/dev/null || fail "Plain did not disconnect"
  tap "ZTNET" '' content-desc checkable
  locate "Connected" >/dev/null || fail "Plain did not reconnect"
  locate "$ipv4" >/dev/null || fail "Plain did not keep its IPv4 address"
  locate "$ipv6" >/dev/null || fail "Plain did not keep its IPv6 address"
  locate "Copy My IPv6" '' content-desc clickable >/dev/null || fail "Plain lost its IPv6 copy control"
  [[ $(member_node) == "$registered" ]] || fail "Reconnecting changed the device registered in Headscale"
  echo "ok: Plain enrolled as a Headscale member and kept both addresses after reconnect"
  adb shell pm clear "$pkg" >/dev/null
fi
