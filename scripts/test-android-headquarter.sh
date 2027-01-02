#!/usr/bin/env bash
# Check the embedded agent with the VPN off and, in Full, with the firewall running.
set -euo pipefail

apk=${1:?usage: test-android-headquarter.sh agent-enabled.apk headquarter-checkout [headquarter|full] [screenshot-dir]}
source_dir=$(realpath "${2:?provide the pinned Headquarter source}")
variant=${3:-headquarter}
screens=${4:-}
if [[ -n $screens ]]; then screens=$(realpath "$screens"); fi
root=$(cd "$(dirname "$0")/.." && pwd)
pkg=io.github.host39.ztnet
job=$((0x48510001))
fail() { echo "FAIL: $*" >&2; exit 1; }

# shellcheck source=scripts/android-ui.sh
source "$root/scripts/android-ui.sh"

[[ $variant = headquarter || $variant = full ]] || fail "unknown variant"
[[ $(git -C "$source_dir" rev-parse HEAD) == "$(cat "$root/apps/apk/headquarter.pin")" ]] ||
  fail "the hub fixture does not match the Android agent pin"
[[ $(adb shell getprop ro.kernel.qemu | tr -d '\r') == 1 ]] || fail "use a disposable emulator"
adb install -r -g "$apk" >/dev/null
adb shell pm clear "$pkg" >/dev/null

# Unwrap the provider's result without printing enrollment material or report values.
provider() {
  local authority=$1 method=$2 output
  shift 2
  output=$(timeout 90 adb shell content call --uri "content://$pkg.$authority" --method "$method" "$@" | tr -d '\r') ||
    return 1
  [[ $output == *result=* ]] || return 1
  output=${output#*result=}
  printf '%s\n' "${output%\}]}"
}

control() {
  provider control "$@" | jq -ec '.ok' 2>/dev/null || fail "agent refused $1"
}

firewall_running() {
  provider firewall status | jq -e '.mode == "firewall-only"' >/dev/null
}

work=$(mktemp -d)
hub=''
firewall=false
cleanup() {
  adb shell rm -f /data/local/tmp/ztnet-variant.xml >/dev/null 2>&1 || true
  if $firewall; then
    provider firewall stop-vpn >/dev/null 2>&1 || true
    adb shell cmd deviceidle whitelist "-$pkg" >/dev/null || true
    adb shell appops set "$pkg" ACTIVATE_VPN default || true
  fi
  if [[ -n $hub ]]; then
    kill "$hub" 2>/dev/null || true
    wait "$hub" 2>/dev/null || true
  fi
  rm -rf -- "$work"
}
trap cleanup EXIT
cd "$work"
encode() { basenc --base64url | tr -d '=\n'; }
openssl genpkey -algorithm ed25519 -out hub.key
openssl req -new -x509 -key hub.key -out hub.crt -subj /CN=hub -days 1
pin=$(openssl pkey -in hub.key -pubout -outform DER | openssl dgst -sha256 -binary | encode)
set +x
token="hq1.$(head -c 9 /dev/urandom | encode).$(head -c 16 /dev/urandom | encode).$pin"
port=$((20000 + RANDOM % 20000))
python3 -I "$source_dir/scripts/agent-android-hub.py" "$port" hub.crt hub.key "$pin" \
  "$((port + 1))" hub.crt hub.key 2>hub.log &
hub=$!
for _ in $(seq 50); do
  (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null && break
  sleep 0.1
done
kill -0 "$hub" || fail "the stand-in hub did not start"

control status | jq -e '.enrolled == false' >/dev/null || fail "unexpected initial enrollment"
# The Settings action supplies the local read-only policy and sends the first report.
launch
tap "Settings"
shows_after_scroll "Headquarter Address" '' content-desc
tap "Headquarter Address" '' content-desc
adb shell input text "10.0.2.2:$port"
dismiss_keyboard
shows_after_scroll "Enrollment Code" '' content-desc
tap "Enrollment Code" '' content-desc
adb shell input text "$token" >/dev/null 2>&1 || fail "could not enter the test code"
unset token
dismiss_keyboard
shows_after_scroll "Connect To Headquarter" '' '' clickable
tap "Connect To Headquarter" '' '' clickable
for _ in $(seq 60); do
  grep -q '^POST /agent/v1/reports 200 ' hub.log && break
  sleep 1
done
grep -q '^POST /agent/v1/reports 200 ' hub.log || fail "Settings did not send the first report"
control policy-get | jq -e '.read_only == true' >/dev/null ||
  fail "Settings enrollment did not start read-only"
enrolled=$(control status | jq -ec 'select(.enrolled == true)') || fail "Settings did not enroll"
fingerprint=$(jq -er '.fingerprint | strings | select(length > 0)' <<< "$enrolled") ||
  fail "the agent did not enroll"
policy='{"fields":["device.uptime"],"read_only":true}'
control policy-set --arg "'$policy'" |
  jq -e '.fields == ["device.uptime"] and .read_only == true' >/dev/null || fail "could not limit sharing"
touch check-consent
control report-now | jq -e '.state == "active"' >/dev/null || fail "the limited report failed"
grep -Fxq 'CONSENT device.uptime' hub.log || fail "the hub did not receive the consented report"

# Before opening the app or calling the provider, force the persisted job to run.
boot_id() { timeout 10 adb shell cat /proc/sys/kernel/random/boot_id 2>/dev/null | tr -d '\r'; }
old_boot=$(boot_id)
[[ -n $old_boot ]] || fail "could not identify the emulator boot"
adb reboot
timeout 90 adb wait-for-device
booted() {
  local current
  current=$(boot_id) || return 1
  [[ -n $current && $current != "$old_boot" ]] &&
    [[ $(timeout 10 adb shell getprop sys.boot_completed | tr -d '\r') == 1 ]]
}
for _ in $(seq 90); do
  booted && break
  sleep 2
done
booted || fail "the emulator did not boot again"
adb shell input keyevent KEYCODE_WAKEUP
adb shell wm dismiss-keyguard
ready_for_report() {
  [[ $(timeout 10 adb shell am get-started-user-state 0 | tr -d '\r') == RUNNING_UNLOCKED ]] &&
    timeout 6 adb shell "toybox nc -w 2 -q 1 10.0.2.2 $port </dev/null" >/dev/null 2>&1
}
for _ in $(seq 30); do
  ready_for_report && break
  sleep 2
done
ready_for_report || fail "the emulator user or hub connection was not ready after reboot"
timeout 30 adb shell cmd jobscheduler get-job-state -u 0 "$pkg" "$job" ||
  fail "the Headquarter job did not survive reboot"
before=$(grep -c '^CONSENT ' hub.log)
timeout 30 adb shell cmd jobscheduler run -f -u 0 "$pkg" "$job"
for _ in $(seq 40); do
  [[ $(grep -c '^CONSENT ' hub.log) -gt "$before" ]] && break
  sleep 1
done
if [[ $(grep -c '^CONSENT ' hub.log) -le "$before" ]]; then
  timeout 30 adb shell cmd jobscheduler get-job-state -u 0 "$pkg" "$job" || true
  timeout 10 adb logcat -d -b main -s Headquarter:W |
    grep -oE 'agent\.android\.(cycle|seal)\.failed' | sort -u >&2 || true
  awk '$1 == "POST" && $2 ~ /^\/agent\/v1\/[a-z-]+$/ && $3 ~ /^[1-5][0-9][0-9]$/ {print $2, $3}' \
    hub.log | tail -10 >&2
  fail "the scheduled job did not report"
fi
control status | jq -e --arg key "$fingerprint" '.enrolled and .fingerprint == $key' >/dev/null ||
  fail "the device identity changed on reboot"

if [[ $variant = full ]]; then
  firewall=true
  adb shell appops set "$pkg" ACTIVATE_VPN allow
  adb shell cmd deviceidle whitelist "+$pkg" >/dev/null
  rules='{"apps":[{"app":"org.example.blocked","mode":"block"}]}'
  provider firewall set-rules --arg "'$rules'" >/dev/null || fail "could not set the fixture rule"
  provider firewall start-vpn >/dev/null || fail "could not start the firewall"
  for _ in $(seq 30); do
    firewall_running && break
    sleep 1
  done
  firewall_running || fail "the firewall-only VPN did not start"
  before=$(grep -c '^CONSENT ' hub.log)
  control report-now | jq -e '.state == "active"' >/dev/null || fail "report with firewall failed"
  [[ $(grep -c '^CONSENT ' hub.log) -gt "$before" ]] || fail "no new report with the firewall running"
  adb shell am start -W -n "$pkg/com.tailscale.ipn.MainActivity" >/dev/null
  shows_after_scroll "Use Only The Firewall"
  tap "Use Only The Firewall"
  tap "Search"
  adb shell input text Trusted%sNetworks
  tap "Page"
  shows_after_scroll "When enrolled, Headquarter keeps reporting while the tunnel pauses if it can reach the hub."
  if [[ -n $screens ]]; then
    adb exec-out screencap -p > "$screens/full-headquarter-trusted-networks.png"
  fi
fi

if grep '^CONSENT ' hub.log | grep -vFx 'CONSENT device.uptime' >/dev/null; then
  fail "a report included fields outside consent"
fi
control disconnect | jq -e '.enrolled == false' >/dev/null || fail "disconnect failed"
control status | jq -e '.enrolled == false' >/dev/null || fail "the device stayed enrolled"
if $firewall; then
  firewall_running || fail "the firewall stopped during the report or disconnect"
  echo "ok: Full reported with the firewall running and left it active on agent disconnect"
fi
echo "ok: $variant reported only uptime after limiting sharing, survived reboot and disconnected"
