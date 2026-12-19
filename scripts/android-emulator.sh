#!/usr/bin/env bash
# Starts a headless Android emulator for scripts/test-android-firewall.sh and waits until it
# booted. Installs the emulator and an x86_64 system image when they are missing. Needs
# ANDROID_HOME (set on GitHub's Ubuntu runners) and KVM.
#
#   scripts/android-emulator.sh [api-level]
set -euo pipefail

# Android 10 is the oldest release the firewall supports (getConnectionOwnerUid, ADR-003).
api=${1:-29}
image="system-images;android-$api;default;x86_64"

sdk=${ANDROID_HOME:?set ANDROID_HOME}
tools="$sdk/cmdline-tools/latest/bin"
log="${RUNNER_TEMP:-/tmp}/emulator.log"
# One device folder for avdmanager and the emulator: their defaults differ between tool versions.
export ANDROID_AVD_HOME="${RUNNER_TEMP:-/tmp}/avd"
mkdir -p "$ANDROID_AVD_HOME"
yes 2>/dev/null | timeout 120 "$tools/sdkmanager" --licenses > /dev/null || true
echo "Installing the emulator and $image"
if ! timeout 900 "$tools/sdkmanager" --install emulator platform-tools "$image" > "$log" 2>&1; then
  tr '\r' '\n' < "$log" | tail -20 >&2
  exit 1
fi
# A here-string, not a pipe: avdmanager may not read the answer, and pipefail would fail on it.
timeout 120 "$tools/avdmanager" create avd --force --name ztnet --package "$image" <<< no ||
  { echo "avdmanager could not create the device" >&2; exit 1; }

export PATH="$sdk/platform-tools:$PATH"
nohup "$sdk/emulator/emulator" -avd ztnet -no-window -no-audio -no-boot-anim -no-snapshot \
  -gpu swiftshader_indirect -camera-back none -camera-front none > "$log" 2>&1 &
emulator=$!

booted() { [[ "$(timeout 10 adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" == 1 ]]; }
for _ in $(seq 150); do
  booted && break
  kill -0 "$emulator" 2>/dev/null || break
  sleep 4
done
booted || {
  echo "The emulator did not boot within 10 minutes" >&2
  tail -80 "$log" >&2
  exit 1
}
echo "Emulator booted: Android $(adb shell getprop ro.build.version.release | tr -d '\r')"
