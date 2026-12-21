#!/usr/bin/env bash
# Checks the reference access policy (#6, ADR-006) on a local Headscale with real devices, and
# that LAN access works while an exit node carries the internet:
#
# - admins reach everything; members reach the lab services, not other people's devices;
# - a restricted member reaches one lab service port and nothing else;
# - tagged lab devices start no connections; untagged people's devices do not reach each other;
# - only the tagged exit device's offer is approved; members and admins may use it, restricted
#   members may not;
# - a member using the exit reaches the internet through it and, with LAN access on, still
#   reaches its own home LAN directly; with LAN access off, the home LAN is gone.
#
#   sudo scripts/test-policy.sh <tailscaled> <tailscale> <headscale>
#
# KEEP=1 leaves the namespaces, devices and work directory running for a look after a failure.
#
# Needs root, /dev/net/tun, ip (iproute2), curl and python3. Builds of upstream tailscaled and
# the tailscale CLI from the tailscale.com version in android/go.mod, and a static Headscale
# (go install github.com/juanfont/headscale/cmd/headscale@v0.29.8). Uses namespaces named zt-*:
# zt-hub (Headscale on a bridge, 10.77.0.1), one per device on that bridge, zt-inet (the
# internet, 203.0.113.2, reachable only through the exit device) and zt-home (the member's home
# LAN, 192.168.77.2, reachable only from the member). Removes them again.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
if [[ $# -ne 3 ]] || [[ ! -x "$1" || ! -x "$2" || ! -x "$3" ]]; then
  echo "Usage: $0 <tailscaled> <tailscale> <headscale>" >&2
  exit 2
fi
tailscaled=$(realpath "$1")
tailscale=$(realpath "$2")
headscale=$(realpath "$3")
[[ $EUID -eq 0 ]] || {
  echo "Run as root" >&2
  exit 2
}

devices=(admin member guest lab exit)
work=$(mktemp -d)
cleanup() {
  local ns
  for ns in $(ip netns list | awk '/^zt-/ { print $1 }'); do
    ip netns pids "$ns" | xargs -r kill 2> /dev/null || true
  done
  sleep 1
  for ns in $(ip netns list | awk '/^zt-/ { print $1 }'); do
    ip netns del "$ns"
  done
  rm -rf -- "$work"
}
trap cleanup EXIT
[[ -z "${KEEP:-}" ]] || trap - EXIT
fail() {
  echo "FAIL: $*" >&2
  tail -n 20 "$work/headscale.log" >&2 || true
  exit 1
}
check() { echo "ok: $*"; }
run_in() {
  local ns=$1
  shift
  ip netns exec "zt-$ns" "$@"
}
ts() {
  local device=$1
  shift
  run_in "$device" "$tailscale" --socket="$work/$device/sock" "$@"
}
hs() { "$headscale" -c "$work/headscale.yaml" "$@"; }
# A TCP connection to address:port that answers within 3 seconds.
reaches() { run_in "$1" curl --noproxy "*" -s -o /dev/null -m 3 "http://$2/"; }

cat > "$work/headscale.yaml" << YAML
server_url: http://10.77.0.1:8080
listen_addr: 10.77.0.1:8080
metrics_listen_addr: 127.0.0.1:9090
grpc_listen_addr: 127.0.0.1:50443
noise:
  private_key_path: $work/noise_private.key
prefixes:
  v4: 100.64.0.0/10
  v6: fd7a:115c:a1e0::/48
  allocation: sequential
# The embedded relay's STUN answers netcheck; its relay itself needs TLS, which the test does
# not set up, so devices connect directly. Without a STUN answer every netcheck fails and rebinds.
derp:
  server:
    enabled: true
    region_id: 999
    region_code: hub
    region_name: Hub
    stun_listen_addr: 10.77.0.1:3478
    private_key_path: $work/derp_server_private.key
    automatically_add_embedded_derp_region: true
    ipv4: 10.77.0.1
  urls: []
  paths: []
  auto_update_enabled: false
database:
  type: sqlite
  sqlite:
    path: $work/db.sqlite
dns:
  magic_dns: true
  base_domain: tailnet.example
  override_local_dns: false
policy:
  mode: file
  path: $ROOT/spec/policy/policy.hujson
unix_socket: $work/headscale.sock
disable_check_updates: true
YAML

# The bridge, one link per device, and the exit device's and the member's extra networks.
ip netns add zt-hub
run_in hub ip link set lo up
run_in hub ip link add br0 type bridge
run_in hub ip addr add 10.77.0.1/24 dev br0
run_in hub ip link set br0 up
address=10
for device in "${devices[@]}"; do
  ip netns add "zt-$device"
  run_in "$device" ip link set lo up
  ip link add eth0 netns "zt-$device" type veth peer name "p-$device" netns zt-hub
  run_in hub ip link set "p-$device" master br0 up
  run_in "$device" ip addr add "10.77.0.$address/24" dev eth0
  run_in "$device" ip link set eth0 up
  # tailscaled picks its interface from the default route (and skips names starting with zt,
  # which it takes for ZeroTier). The hub routes nowhere further.
  [[ "$device" == exit ]] || run_in "$device" ip route add default via 10.77.0.1
  address=$((address + 1))
done
link() {
  ip link add "$3" netns "zt-$1" type veth peer name "$4" netns "zt-$2"
  run_in "$1" ip addr add "$5" dev "$3"
  run_in "$2" ip addr add "$6" dev "$4"
  run_in "$1" ip link set "$3" up
  run_in "$2" ip link set "$4" up
}
ip netns add zt-inet
run_in inet ip link set lo up
# The web server sits one hop past the exit's uplink: an exit node never forwards to its own
# LANs (upstream treats an exit like guest Wi-Fi), so it must not be on a connected subnet.
link exit inet wan inet 10.99.0.1/30 10.99.0.2/30
run_in inet ip addr add 203.0.113.2/32 dev lo
run_in inet ip route add 100.64.0.0/10 via 10.99.0.1
run_in exit ip route add default via 10.99.0.2
run_in exit sysctl -qw net.ipv4.ip_forward=1
ip netns add zt-home
run_in home ip link set lo up
link member home lan0 lan0 192.168.77.1/24 192.168.77.2/24

# Listeners: two lab services, a web page on the internet and one on the member's home LAN.
serve() { run_in "$1" python3 -m http.server --bind "$2" "$3" > /dev/null 2>&1 & }
serve lab 0.0.0.0 443
serve lab 0.0.0.0 8080
serve inet 203.0.113.2 80
serve home 192.168.77.2 80
for device in "${devices[@]}"; do
  serve "$device" 0.0.0.0 9000
done

run_in hub "$headscale" serve -c "$work/headscale.yaml" > "$work/headscale.log" 2>&1 &
for _ in $(seq 50); do
  hs users list > /dev/null 2>&1 && break
  sleep 0.2
done
for person in admin member guest; do
  hs users create "$person" --email "$person@example.com" > /dev/null
done
user_id() { hs users list -o json | python3 -c "import json, sys
print(next(u['id'] for u in json.load(sys.stdin) if u['name'] == '$1'))"; }
key() { hs preauthkeys create --user "$(user_id "$1")" --expiration 1h "${@:2}" | tail -n 1; }

join() {
  local device=$1 key=$2
  shift 2
  mkdir -p "$work/$device"
  run_in "$device" "$tailscaled" --no-logs-no-support --state="$work/$device/state" --statedir="$work/$device" \
    --socket="$work/$device/sock" --tun="ts-$device" > "$work/$device/log" 2>&1 &
  for _ in $(seq 50); do
    [[ -S "$work/$device/sock" ]] && break
    sleep 0.2
  done
  ts "$device" up --login-server=http://10.77.0.1:8080 --auth-key="$key" --hostname="$device" \
    --netfilter-mode=off --accept-dns=false "$@" > /dev/null || fail "$device did not join"
}
join admin "$(key admin)"
join member "$(key member)"
join guest "$(key guest)"
join lab "$(key admin --tags tag:lab)"
join exit "$(key admin --tags tag:exit)" --advertise-exit-node
check "five devices joined: admin, member, guest, tagged lab and tagged exit"
# The policy's own tests resolve people through their devices, so they run once all have joined.
hs policy check --file "$ROOT/spec/policy/policy.hujson" > /dev/null ||
  fail "Headscale rejects the policy or one of its tests"
check "Headscale accepts the policy and its tests pass"

ip_of() { ts "$1" ip -4; }
declare -A ip
for device in "${devices[@]}"; do
  ip[$device]=$(ip_of "$device")
done

# Direct paths first, so that a denied connection below fails on the policy, not on a path still
# retrying through the unreachable relay. Disco pings work whatever the policy allows, but only
# between peers: devices that the policy keeps apart in both directions never see each other.
for from in "${devices[@]}"; do
  for to in "${devices[@]}"; do
    [[ "$from" != "$to" ]] || continue
    grep -q "^${ip[$to]} " <<< "$(ts "$from" status)" || continue
    for _ in $(seq 10); do
      ts "$from" ping --timeout=2s -c 5 "${ip[$to]}" > /dev/null 2>&1 && continue 2
    done
    fail "no direct path from $from to $to"
  done
done

allowed() {
  reaches "$1" "$2" || fail "$3"
}
denied() {
  ! reaches "$1" "$2" || fail "$3"
}
allowed admin "${ip[lab]}:8080" "admin cannot reach a lab service"
allowed admin "${ip[member]}:9000" "admin cannot reach a member's device"
allowed admin "${ip[guest]}:9000" "admin cannot reach a restricted member's device"
check "admins reach every device"
allowed member "${ip[lab]}:443" "member cannot reach lab port 443"
allowed member "${ip[lab]}:8080" "member cannot reach lab port 8080"
denied member "${ip[guest]}:9000" "member reaches another person's device"
denied member "${ip[admin]}:9000" "member reaches an admin's device"
check "members reach every lab service and no other person's device"
allowed guest "${ip[lab]}:443" "restricted member cannot reach the one allowed lab service"
denied guest "${ip[lab]}:8080" "restricted member reaches a lab port outside the policy"
denied guest "${ip[member]}:9000" "restricted member reaches a member's device"
denied guest "${ip[exit]}:9000" "restricted member reaches the exit device"
check "restricted members reach one lab service and nothing else"
denied lab "${ip[member]}:9000" "a lab device starts a connection to a member"
denied lab "${ip[admin]}:9000" "a lab device starts a connection to an admin"
check "lab devices start no connections"

# Exit nodes: only the tagged device's offer is approved, and only allowed people see it.
offers() {
  ts "$1" status --json | python3 -c "import json, sys
peers = json.load(sys.stdin).get('Peer') or {}
print(' '.join(sorted(p['HostName'] for p in peers.values() if p.get('ExitNodeOption'))))"
}
for _ in $(seq 20); do
  [[ "$(offers member)" == exit ]] && break
  sleep 1
done
[[ "$(offers member)" == exit ]] || fail "member does not see the exit node: '$(offers member)'"
[[ "$(offers admin)" == exit ]] || fail "admin does not see the exit node: '$(offers admin)'"
[[ -z "$(offers guest)" ]] || fail "restricted member sees an exit node: '$(offers guest)'"
if ts guest set --exit-node="${ip[exit]}" > /dev/null 2>&1; then
  fail "restricted member could select the exit node"
fi
check "only members and admins may use the exit node"

join_rogue() {
  mkdir -p "$work/rogue"
  ip netns add zt-rogue
  run_in rogue ip link set lo up
  ip link add eth0 netns zt-rogue type veth peer name p-rogue netns zt-hub
  run_in hub ip link set p-rogue master br0 up
  run_in rogue ip addr add 10.77.0.20/24 dev eth0
  run_in rogue ip link set eth0 up
  run_in rogue "$tailscaled" --no-logs-no-support --state="$work/rogue/state" --statedir="$work/rogue" \
    --socket="$work/rogue/sock" --tun=ts-rogue > "$work/rogue/log" 2>&1 &
  for _ in $(seq 50); do
    [[ -S "$work/rogue/sock" ]] && break
    sleep 0.2
  done
  run_in rogue "$tailscale" --socket="$work/rogue/sock" up --login-server=http://10.77.0.1:8080 \
    --auth-key="$(key member)" --hostname=rogue --netfilter-mode=off --accept-dns=false --advertise-exit-node > /dev/null ||
    fail "rogue did not join"
}
join_rogue
sleep 3
[[ "$(offers admin)" == exit ]] || fail "an untagged device's exit offer was approved: '$(offers admin)'"
check "an untagged device's exit offer stays unapproved"

# LAN access while an exit node carries the internet.
denied member 203.0.113.2:80 "member reaches the internet without the exit node"
ts member set --exit-node="${ip[exit]}" --exit-node-allow-lan-access=true ||
  fail "member could not select the exit node"
for _ in $(seq 20); do
  reaches member 203.0.113.2:80 && break
  sleep 1
done
allowed member 203.0.113.2:80 "member does not reach the internet through the exit node"
allowed member 192.168.77.2:80 "member loses its home LAN while using the exit with LAN access on"
check "with LAN access on, the exit carries the internet and the home LAN stays reachable"
ts member set --exit-node-allow-lan-access=false
sleep 1
denied member 192.168.77.2:80 "member reaches its home LAN with LAN access off"
check "with LAN access off, the home LAN goes through the exit and is unreachable"

echo "All policy checks passed."
