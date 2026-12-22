#!/usr/bin/env bash
# Checks the desktop app's Debian package (#12, docs/desktop.md) on a virtual screen:
#
# - the package is `ztnet-desktop`, depends on `ztnet` and brings one desktop entry;
# - the app opens its window and reads both local services;
# - the page works: its keyboard shortcut for the connect switch reaches the network service;
# - closing the window with a tray keeps the app running, and starting it again brings it back.
#
#   scripts/test-desktop.sh <ztnet-desktop.deb> [screenshot.png]
#
# Needs the package's own libraries (WebKitGTK), Xvfb, xdotool, dbus-run-session, python3 and,
# for the screenshot, ImageMagick. scripts/test-desktop-services.py stands in for the services.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
deb=${1-}
[[ -f "$deb" ]] || {
  echo "Usage: $0 <ztnet-desktop.deb> [screenshot.png]" >&2
  exit 2
}
if [[ -z "${ZTNET_TEST_SESSION-}" ]]; then
  ZTNET_TEST_SESSION=1 exec xvfb-run --auto-servernum --server-args="-screen 0 1280x860x24" \
    dbus-run-session -- bash "$0" "$@"
fi

work=$(mktemp -d)
pids=()
cleanup() {
  for pid in "${pids[@]}"; do kill "$pid" 2> /dev/null || true; done
  wait 2> /dev/null || true
  rm -rf -- "$work"
}
trap cleanup EXIT
die() {
  echo "FAILED: $*" >&2
  tail -n 20 "$work/app.log" "$work/requests" >&2 || true
  exit 1
}
# until_true <what> <command>...: waits up to 30 seconds.
until_true() {
  local what=$1
  shift
  for _ in $(seq 60); do
    if "$@" > /dev/null 2>&1; then
      echo "ok: $what"
      return
    fi
    sleep 0.5
  done
  die "$what"
}

[[ "$(dpkg-deb -f "$deb" Package)" == ztnet-desktop ]] || die "the package has another name"
[[ ", $(dpkg-deb -f "$deb" Depends)," == *", ztnet,"* ]] || die "the package does not depend on ztnet"
dpkg-deb -x "$deb" "$work/root"
entries=$(find "$work/root/usr/share/applications" -name '*.desktop')
[[ $(wc -l <<< "$entries") -eq 1 ]] || die "not one desktop entry: $entries"
grep -q '^Exec=ztnet-desktop' "$entries" || die "the desktop entry starts something else"
[[ -x "$work/root/usr/bin/ztnet-desktop" ]] || die "no /usr/bin/ztnet-desktop"
echo "ok: the package, its dependency and its desktop entry"

export HOME=$work/home XDG_CONFIG_HOME=$work/home/.config XDG_DATA_HOME=$work/home/.local/share
export XDG_CACHE_HOME=$work/home/.cache XDG_RUNTIME_DIR=$work/run
export ZTNET_DESKTOP_SOCKET=$work/network.sock ZTNET_FIREWALL_SOCKET=$work/firewall.sock
mkdir -p "$HOME" && install -d -m 0700 "$XDG_RUNTIME_DIR"
python3 -I "$ROOT/scripts/test-desktop-services.py" "$ZTNET_DESKTOP_SOCKET" "$ZTNET_FIREWALL_SOCKET" \
  "$work/requests" &
pids+=($!)
until_true "the stand-in services run" test -S "$ZTNET_FIREWALL_SOCKET"

app="$work/root/usr/bin/ztnet-desktop"
"$app" > "$work/app.log" 2>&1 &
main=$!
pids+=("$main")
window() {
  xdotool search --onlyvisible --name '^ZTNET$' | head -n 1 | grep .
}
until_true "the window opens" window
until_true "the app reads the network" grep -q '"op": "state"' "$work/requests"
until_true "the app reads the firewall" grep -q '"op": "activity"' "$work/requests"

toggled() {
  xdotool windowfocus "$(window)" key ctrl+shift+c
  sleep 1
  grep -q '"on": true, "op": "connect"' "$work/requests"
}
until_true "Ctrl+Shift+C turns the network on" toggled
if [[ -n "${2-}" ]]; then
  sleep 2
  import -window "$(window)" "$2"
fi

xdotool windowquit "$(window)" 2> /dev/null || true
sleep 1
if kill -0 "$main" 2> /dev/null; then
  echo "ok: the app keeps running in the tray"
  "$app" > /dev/null 2>&1 || true
  until_true "starting it again shows the window" window
else
  die "closing the window ended the app"
fi
echo "All desktop checks passed."
