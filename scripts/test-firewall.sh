#!/usr/bin/env bash
# Runs the firewall helper (#32, ADR-003) in a network namespace against a stand-in internet and
# checks what the issue accepts on:
#
# - Block Everything cuts an app off the internet while the LAN and the tailnet stay open;
# - Only These Sites reaches a listed domain and a listed CIDR and nothing else;
# - a rule for a path applies to that program, and one for an AppImage to what runs inside it;
# - a program outside any app's unit does not decide for the apps started after it;
# - a DNS answer nobody asked for opens nothing;
# - a rootless Podman container's connections follow the unit they are made in;
# - other apps and system services are unaffected; blocked attempts reach Activity;
# - a user outside the ztnet group cannot change rules;
# - a change from a remote session rolls back unless confirmed, a confirmed one is saved;
# - turned off, the rules stay saved and nothing is blocked, also after a restart; on again they hold;
# - with the helper killed, blocks hold, a new app's traffic waits, and DNS keeps working;
# - a restarted helper loads the saved rules; a flushed ruleset is loaded again; deleting the table leaves nothing of ZTNET.
#
#   sudo scripts/test-firewall.sh <ztnet-firewalld>
#
# Needs root, cgroup v2 at /sys/fs/cgroup, kernel 5.13 or later, nft, ip, nsenter, setpriv,
# python3 and pasta. The helper runs with the capabilities its unit gives it. Uses the namespaces
# zt-dev (the device) and zt-net (LAN at 10.9.0.1, internet at 203.0.113.0/24, a tailnet peer at
# 100.64.0.1) and the cgroup /sys/fs/cgroup/ztnet-test, whose
# units stand in for desktop apps; removes them again. `nsenter` keeps /sys/fs/cgroup, which
# `ip netns exec` would hide.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
helper=${1-}
[[ -x "$helper" ]] || {
  echo "Usage: $0 <ztnet-firewalld>" >&2
  exit 2
}
helper=$(realpath "$helper")
[[ $EUID -eq 0 ]] || {
  echo "Run as root" >&2
  exit 2
}

APP_UID=4242
CGROUP=/sys/fs/cgroup/ztnet-test
APPS=$CGROUP/user@$APP_UID.service/app.slice
work=$(mktemp -d)
chmod 0755 "$work"
# The stand-in apps run as another user, who may not read the checkout.
install -m 0755 "$ROOT/scripts/test-firewall-net.py" "$work/net.py"
install -m 0755 "$helper" "$work/ztnet-firewalld"
NET=$work/net.py
helper=$work/ztnet-firewalld
export ZTNET_FIREWALL_SOCKET=$work/firewall.sock
daemon=''
server=''
# As setpriv takes them: CAP_NET_ADMIN is +net_admin.
unit=$ROOT/apps/linux/packaging/ztnet-firewalld.service
capabilities=-all$(sed -n 's/^CapabilityBoundingSet=//p' "$unit" | tr ' ' '\n' | sed 's/^CAP_/,+/' | tr -d '\n' | tr '[:upper:]' '[:lower:]')

check() {
  echo "ok: $1"
}
die() {
  echo "FAILED: $*" >&2
  [[ ! -f "$work/daemon.log" ]] || sed 's/^/helper: /' "$work/daemon.log" >&2
  exit 1
}
cleanup() {
  [[ -z "$daemon" ]] || kill -9 "$daemon" 2>/dev/null || true
  [[ -z "$server" ]] || kill "$server" 2>/dev/null || true
  sleep 0.2
  ip netns del zt-dev 2>/dev/null || true
  ip netns del zt-net 2>/dev/null || true
  [[ ! -d "$CGROUP" ]] || find "$CGROUP" -depth -type d -exec rmdir {} + 2>/dev/null || true
  rm -rf -- "$work"
}
trap cleanup EXIT

dev() {
  nsenter --net=/run/netns/zt-dev "$@"
}
start_helper() {
  # Not through dev(): $! must be the helper itself, not a subshell around it.
  nsenter --net=/run/netns/zt-dev setpriv --bounding-set "$capabilities" --inh-caps -all --no-new-privs \
    "$helper" daemon --rules "$work/rules.json" --state "$work/state" --socket "$ZTNET_FIREWALL_SOCKET" \
    --confirm-seconds 4 >> "$work/daemon.log" 2>&1 &
  daemon=$!
  for _ in $(seq 50); do
    [[ -S "$ZTNET_FIREWALL_SOCKET" ]] && "$helper" status >/dev/null 2>&1 && return 0
    sleep 0.1
  done
  die "the helper did not start"
}
# Runs the stand-in client as the app with this application ID, in its own unit's cgroup, with
# the interpreter in $python, the variables in $environment and the command in $wrapper before it.
python=$(realpath "$(command -v python3)")
environment=()
wrapper=()
app() {
  local id=$1
  shift
  start_in "$APPS/app-test-$id-1.scope" "$@"
}
start_in() {
  local unit=$1
  shift
  mkdir -p "$unit"
  # shellcheck disable=SC2016 # expanded by the inner shell
  dev sh -c 'echo $$ > "$1/cgroup.procs" && shift && exec "$@"' sh "$unit" \
    setpriv --reuid "$APP_UID" --regid "$APP_UID" --clear-groups \
    env PYTHONHOME="$(python3 -c 'import sys; print(sys.prefix)')" "${environment[@]}" "${wrapper[@]}" "$python" "$NET" "$@"
}
allowed() {
  app "$@" || die "$1 could not: ${*:2}"
}
refused() {
  if app "$@"; then
    die "$1 could: ${*:2}"
  fi
}

modprobe -a nfnetlink_queue nft_queue nfnetlink_log nft_log nft_socket 2>/dev/null || true

ip netns add zt-dev
ip netns add zt-net
ip link add dev0 netns zt-dev type veth peer name net0 netns zt-net
ip -n zt-dev addr add 10.9.0.2/24 dev dev0
ip -n zt-net addr add 10.9.0.1/24 dev net0
for address in 203.0.113.1 203.0.113.2 203.0.113.9 100.64.0.1; do
  ip -n zt-net addr add "$address/32" dev lo
done
for namespace in zt-dev zt-net; do
  ip -n "$namespace" link set lo up
done
ip -n zt-dev link set dev0 up
ip -n zt-net link set net0 up
ip -n zt-dev route add default via 10.9.0.1
# As a second VPN adds it: no gateway, and yet not the local network.
ip -n zt-dev route add 203.0.113.0/24 dev dev0 scope link
nsenter --net=/run/netns/zt-net python3 -I "$NET" serve &
server=$!
for _ in $(seq 50); do
  dev python3 -I "$NET" connect 203.0.113.1 8080 && break
  sleep 0.1
done

cat > "$work/rules.json" <<RULES
{
  "apps": [
    { "app": "test.blocked", "mode": "block" },
    { "app": "$work/tool", "mode": "block" },
    { "app": "$work/Paint.AppImage", "mode": "block" },
    { "app": "test.limited", "mode": "limit", "sites": ["site.test", "203.0.113.9/32"] }
  ]
}
RULES
start_helper
grep -q "Firewall: enforcing" <<< "$("$helper" status)" || die "the table is not loaded"

allowed test.other connect 203.0.113.1 8080
dev python3 -I "$NET" connect 203.0.113.1 8080 || die "a system service lost the internet"
check "an app without a rule and system services reach the internet"

refused test.blocked connect 203.0.113.1 8080
allowed test.blocked connect 10.9.0.1 8080
allowed test.blocked connect 100.64.0.1 8080
allowed test.blocked resolve site.test
check "Block Everything cuts the internet and keeps the LAN, the tailnet and DNS"

# The programs are copies of the interpreter, so the helper sees their own paths.
mkdir -p "$work/mount/usr/bin"
install -m 0755 "$python" "$work/tool"
install -m 0755 "$python" "$work/mount/usr/bin/paint"
stock=$python
python=$work/tool
refused test.tool connect 203.0.113.1 8080
python=$work/mount/usr/bin/paint
allowed test.unpacked connect 203.0.113.1 8080
environment=("APPIMAGE=$work/Paint.AppImage" "APPDIR=$work/mount")
refused test.paint connect 203.0.113.1 8080
python=$stock
allowed test.opened connect 203.0.113.1 8080
environment=()
check "a rule for a path applies to that program, and one for an AppImage only to what runs inside it"

start_in "$APPS" connect 203.0.113.1 8080 || die "a program outside any app's unit lost the internet"
python=$work/tool
refused test.late connect 203.0.113.1 8080
python=$stock
check "a program outside any app's unit does not decide for the apps started after it"

# pasta is the process that carries a rootless container's traffic: it runs as the person, in a
# user namespace, and makes the container's connections with sockets of its own.
wrapper=(pasta --config-net --no-map-gw --quiet --)
allowed test.container connect 203.0.113.1 8080
refused test.blocked connect 203.0.113.1 8080
allowed test.blocked connect 10.9.0.1 8080
wrapper=()
check "a rootless container reaches the internet, and not from a blocked unit"

allowed test.limited fetch site.test 8080
allowed test.limited connect 203.0.113.9 8080
refused test.limited connect 203.0.113.1 8080
refused test.limited fetch other.test 8080
allowed test.limited connect 10.9.0.1 8080
check "Only These Sites reaches a listed domain and CIDR and nothing else"

"$helper" activity > "$work/activity"
grep -q "test.blocked  203.0.113.1  app blocked" "$work/activity" || die "no Block Everything entry: $(cat "$work/activity")"
grep -q "test.limited  203.0.113.1 (other.test)  not in sites" "$work/activity" ||
  die "no Only These Sites entry: $(cat "$work/activity")"
check "blocked attempts reach Activity with app, destination, domain and reason"

nsenter --net=/run/netns/zt-net python3 -I "$NET" forge site.test 203.0.113.1 10.9.0.2
sleep 1
refused test.limited connect 203.0.113.1 8080
check "a DNS answer nobody asked for opens nothing"

if setpriv --reuid "$APP_UID" --regid "$APP_UID" --clear-groups "$helper" block test.other 2>"$work/error"; then
  die "a user outside the ztnet group changed rules"
fi
grep -q "only root and the ztnet group" "$work/error" || die "unexpected error: $(cat "$work/error")"
check "a user outside the ztnet group cannot change rules"

# This script runs outside any logind session, so the helper treats it as a remote caller.
grep -q "Applied from a remote session" <<< "$("$helper" block test.other)" || die "the change was not pending"
refused test.other connect 203.0.113.1 8080
grep -q test.other "$work/rules.json" && die "a pending change was saved"
sleep 5
allowed test.other connect 203.0.113.1 8080
check "an unconfirmed remote change rolls back"

"$helper" block test.other >/dev/null
"$helper" confirm >/dev/null
sleep 5
refused test.other connect 203.0.113.1 8080
grep -q test.other "$work/rules.json" || die "the confirmed change was not saved"
check "a confirmed remote change stays and is saved"

"$helper" off > /dev/null
"$helper" confirm > /dev/null
allowed test.blocked connect 203.0.113.1 8080
kill -9 "$daemon"
wait "$daemon" 2>/dev/null || true
rm -f "$ZTNET_FIREWALL_SOCKET"
start_helper
grep -q "Firewall: off" <<< "$("$helper" status)" || die "the restarted helper turned the firewall on"
allowed test.blocked connect 203.0.113.1 8080
"$helper" on > /dev/null
"$helper" confirm > /dev/null
refused test.blocked connect 203.0.113.1 8080
# The restart forgot what names resolved to; the answer to this fetch teaches it again.
allowed test.limited fetch site.test 8080
check "turned off nothing is blocked, also after a restart, and on again the saved rules hold"

kill -9 "$daemon"
wait "$daemon" 2>/dev/null || true
daemon=''
refused test.blocked connect 203.0.113.1 8080
refused test.fresh connect 203.0.113.1 8080
allowed test.limited resolve other.test
allowed test.limited fetch site.test 8080
check "with the helper killed, blocks hold, a new app waits and DNS works"

rm -f "$ZTNET_FIREWALL_SOCKET"
start_helper
allowed test.fresh connect 203.0.113.1 8080
refused test.other connect 203.0.113.1 8080
refused test.blocked connect 203.0.113.1 8080
check "a restarted helper loads the saved rules and lets new apps through"

# As Debian's nftables.conf does on a restart or a reload of nftables.service.
dev nft flush ruleset
for _ in $(seq 100); do
  grep -q "Firewall: enforcing" <<< "$("$helper" status)" && break
  sleep 0.1
done
refused test.blocked connect 203.0.113.1 8080
check "after a flush of the ruleset the helper puts its table back"

kill -9 "$daemon"
wait "$daemon" 2>/dev/null || true
daemon=''
dev nft delete table inet ztnet
if grep -q ztnet <<< "$(dev nft list tables)"; then
  die "the ZTNET table is still there"
fi
allowed test.blocked connect 203.0.113.1 8080
check "deleting the table, as package removal does, leaves nothing of ZTNET"
