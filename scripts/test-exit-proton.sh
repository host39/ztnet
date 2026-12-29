#!/usr/bin/env bash
# Runs the ProtonVPN exit node recipe (apps/exit, #47, ADR-007) as it ships, on Docker (the Compose
# file) or on Podman (the Quadlet files), with a stand-in for ProtonVPN, a local Headscale and two
# real devices, and checks that:
#
# - the exit is offered only while the Proton tunnel is up, and comes back with it;
# - internet traffic and DNS of a device using the exit leave through the tunnel;
# - tailnet and home LAN traffic do not;
# - nothing leaves through the lab's own uplink when the tunnel is down or its interface is gone;
# - the exit comes back after proton-pack restarts, or on Podman is killed.
#
#   sudo scripts/test-exit-proton.sh <docker|podman> <tailscaled> <tailscale> <headscale>
#
# KEEP=1 leaves everything running for a look after a failure.
#
# Needs root, Docker with Compose or Podman with systemd, a `proton-pack` image in it
# (docs/exit-proton.md), kernel WireGuard, wg, ip, nft, iptables-nft, nsenter, curl and python3. The
# binaries are the ones scripts/test-policy.sh uses. On Podman it installs the recipe in /etc, where
# there must be none yet, and removes it again.
#
# The container network zt-lab (10.78.0.0/24) is the lab. Namespaces on it: zt-hub (Headscale), zt-lab
# (a tagged lab device), zt-member and zt-proton, which is both the Proton server and the internet
# (203.0.113.2, and 9.9.9.9 for DNS). The host routes those two addresses there, so the lab uplink
# reaches the internet too; each answer names the address the request came from, which tells the
# two ways apart. Takes about five minutes, because WireGuard notices a dead server after three.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
engine=${1-}
if [[ $# -ne 4 || ! "$engine" =~ ^(docker|podman)$ || ! -x "$2" || ! -x "$3" || ! -x "$4" ]]; then
  echo "Usage: $0 <docker|podman> <tailscaled> <tailscale> <headscale>" >&2
  exit 2
fi
shift
tailscaled=$(realpath "$1")
tailscale=$(realpath "$2")
headscale=$(realpath "$3")
[[ $EUID -eq 0 ]] || {
  echo "Run as root" >&2
  exit 2
}

settings=/etc/ztnet-exit
units=/etc/containers/systemd
if [[ "$engine" == podman ]] && { [[ -e "$settings" ]] || compgen -G "$units/exit-proton*" > /dev/null; }; then
  echo "This computer has an exit node already" >&2
  exit 2
fi

hub=10.78.0.2
proton=10.78.0.3
internet=203.0.113.2
tunnel=10.2.0.2 # The address proton-pack gives proton0.
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
# The broker validates upstream TLS even in the fixture. The test CA is trusted only by the
# broker under test and exists only for this run.
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj '/CN=Proton fixture CA' \
  -keyout "$work/ca.key" -out "$work/fixture-ca.pem" 2> "$work/tls.log"
openssl req -new -newkey rsa:2048 -nodes -subj '/CN=proton.fixture.test' \
  -keyout "$work/server.key" -out "$work/server.csr" 2>> "$work/tls.log"
printf '%s\n' 'subjectAltName=DNS:proton.fixture.test' 'extendedKeyUsage=serverAuth' > "$work/server.ext"
openssl x509 -req -in "$work/server.csr" -CA "$work/fixture-ca.pem" -CAkey "$work/ca.key" \
  -CAcreateserial -days 1 -extfile "$work/server.ext" -out "$work/server.pem" 2>> "$work/tls.log"
compose() {
  PROTON_COUNTRY=ch TS_LOGIN_SERVER="http://$hub:8080" \
    docker compose -f "$ROOT/apps/exit/compose.yaml" -f "$work/override.yaml" "$@"
}

# What each engine does its own way.
docker_network() {
  docker network create --subnet 10.78.0.0/24 --gateway 10.78.0.1 --ip-range 10.78.0.128/25 \
    -o com.docker.network.bridge.name=zt-lab zt-lab > /dev/null
}
docker_start() {
  compose up --detach --quiet-pull 2> "$work/compose.log" || {
    cat "$work/compose.log" >&2
    return 1
  }
}
docker_container() { compose ps -q protonvpn; }
docker_logs() { compose logs --tail 30; }
docker_restart() { compose restart --timeout 2 --no-deps protonvpn 2> /dev/null; }
docker_remove() {
  compose down --volumes --timeout 2
  docker network rm zt-lab
}

# The shipped files with the test's addresses added, installed as the guide says.
podman_network() {
  install -d "$units"
  cp "$ROOT"/apps/exit/quadlet/* "$units/"
  ln -s exit-proton@.container "$units/exit-proton@ch.container"
  cat >> "$units/exit-proton.network" << 'UNIT'
[Network]
Subnet=10.78.0.0/24
Gateway=10.78.0.1
IPRange=10.78.0.128/25
PodmanArgs=--interface-name=zt-lab
UNIT
  cat >> "$units/exit-proton@.container" << UNIT
[Container]
Environment=PROTON_API_URL=https://proton.fixture.test
Environment=PROTONPACK_CONTROL_DNS=$proton
Environment=SSL_CERT_FILE=/run/fixture-ca.pem
Volume=$work/fixture-ca.pem:/run/fixture-ca.pem:ro
UNIT
  systemctl daemon-reload
  systemctl start exit-proton-network.service
  # Podman makes the bridge with the first container, and the lab is needed before.
  ip link add zt-lab type bridge
  ip addr add 10.78.0.1/24 dev zt-lab
  ip link set zt-lab up
}
podman_start() {
  install -d -m 0700 "$settings"
  install -m 0600 "$work/admin-token" "$work/tailscale-auth-key" "$settings/"
  install -m 0644 "$ROOT/apps/exit/exit-node.sh" "$ROOT/apps/exit/tunnel-resolv.conf" "$settings/"
  echo "TS_LOGIN_SERVER=http://$hub:8080" > "$settings/env"
  systemctl start exit-proton@ch.service
}
podman_container() { echo exit-proton-ch; }
podman_logs() { journalctl --no-pager --lines 60 --unit 'exit-proton*'; }
podman_restart() { podman kill exit-proton-ch > /dev/null; }
podman_remove() {
  systemctl stop exit-proton@ch.service exit-proton-network.service
  rm -rf -- "$settings" "$units"/exit-proton*
  systemctl daemon-reload
  podman volume rm exit-proton-ch-protonvpn exit-proton-ch-tailscale
  podman network rm exit-proton
  ip link del zt-lab
}

cleanup() {
  local ns
  # Without errexit, so each step runs whatever the ones before it left.
  "${engine}_remove" > /dev/null 2>&1 || true
  for ns in hub proton lab member; do
    ip netns pids "zt-$ns" 2> /dev/null | xargs -r kill 2> /dev/null || true
  done
  sleep 1
  for ns in hub proton lab member; do
    ip netns del "zt-$ns" 2> /dev/null || true
  done
  rm -rf -- "$work"
}
trap cleanup EXIT
[[ -z "${KEEP:-}" ]] || trap - EXIT
in_exit() { nsenter --net="/proc/$("$engine" inspect -f '{{.State.Pid}}' "$("${engine}_container")")/ns/net" "$@"; }
fail() {
  echo "FAIL: $*" >&2
  "${engine}_logs" >&2 || true
  tail -n 20 "$work/headscale.log" >&2 || true
  in_exit ip rule >&2 || true
  in_exit nft list ruleset >&2 || true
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
# until_true <seconds> <command...>
until_true() {
  local end=$((SECONDS + $1))
  shift
  until "$@"; do
    ((SECONDS < end)) || return 1
    sleep 1
  done
}
# The address a web server sees when <namespace> asks it; nothing when there is no answer.
source_at() { run_in "$1" curl --noproxy "*" -s -m 3 "http://$2/" || true; }

cat > "$work/headscale.yaml" << YAML
server_url: http://$hub:8080
listen_addr: $hub:8080
metrics_listen_addr: 127.0.0.1:9090
grpc_listen_addr: 127.0.0.1:50443
noise:
  private_key_path: $work/noise_private.key
prefixes:
  v4: 100.64.0.0/10
  v6: fd7a:115c:a1e0::/48
  allocation: sequential
# Only the embedded relay's STUN is used; see scripts/test-policy.sh.
derp:
  server:
    enabled: true
    region_id: 999
    region_code: hub
    region_name: Hub
    stun_listen_addr: $hub:3478
    private_key_path: $work/derp_server_private.key
    automatically_add_embedded_derp_region: true
    ipv4: $hub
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
cat > "$work/override.yaml" << YAML
services:
  protonvpn:
    environment:
      PROTON_API_URL: https://proton.fixture.test
      PROTONPACK_CONTROL_DNS: $proton
      SSL_CERT_FILE: /run/fixture-ca.pem
    volumes:
      - $work/fixture-ca.pem:/run/fixture-ca.pem:ro
networks:
  default:
    name: zt-lab
    external: true
secrets:
  admin-token:
    file: $work/admin-token
  tailscale-auth-key:
    file: $work/tailscale-auth-key
YAML

"${engine}_network"
attach() {
  ip netns add "zt-$1"
  run_in "$1" ip link set lo up
  ip link add "p-$1" type veth peer name eth0 netns "zt-$1"
  ip link set "p-$1" master zt-lab up
  run_in "$1" ip addr add "$2/24" dev eth0
  run_in "$1" ip link set eth0 up
  run_in "$1" ip route add default via 10.78.0.1
}
attach hub "$hub"
attach proton "$proton"
attach lab 10.78.0.10
attach member 10.78.0.11

# The Proton server, and the internet behind it. A copy of wg, because Ubuntu's AppArmor profile
# keeps /usr/bin/wg from reading a key in the work directory.
mkdir "$work/bin"
cp "$(command -v wg)" "$work/bin/wg"
PATH="$work/bin:$PATH"
(
  umask 077
  wg genkey > "$work/proton.key"
)
run_in proton ip link add wg0 type wireguard
run_in proton wg set wg0 listen-port 51820 private-key "$work/proton.key"
run_in proton ip link set wg0 up
run_in proton ip route add "$tunnel/32" dev wg0
for address in "$internet" 9.9.9.9 10.2.0.1; do
  run_in proton ip addr add "$address/32" dev lo
  ip route add "$address/32" via "$proton" dev zt-lab
done
run_in proton python3 "$ROOT/scripts/test-exit-proton.py" "$proton" "$(wg pubkey < "$work/proton.key")" \
  "$work/server.pem" "$work/server.key" > "$work/proton.log" 2>&1 &

run_in hub "$headscale" serve -c "$work/headscale.yaml" > "$work/headscale.log" 2>&1 &
up() { hs users list > /dev/null 2>&1; }
until_true 15 up || fail "Headscale did not start"
for person in admin member; do
  hs users create "$person" --email "$person@example.com" > /dev/null
done
user_id() { hs users list -o json | python3 -c "import json, sys
print(next(u['id'] for u in json.load(sys.stdin) if u['name'] == '$1'))"; }
key() { hs preauthkeys create --user "$(user_id "$1")" --expiration 1h "${@:2}" | tail -n 1; }

join() {
  local device=$1 key=$2
  mkdir -p "$work/$device"
  run_in "$device" "$tailscaled" --no-logs-no-support --state="$work/$device/state" --statedir="$work/$device" \
    --socket="$work/$device/sock" --tun="ts-$device" > "$work/$device/log" 2>&1 &
  until_true 10 test -S "$work/$device/sock" || fail "tailscaled did not start for $device"
  ts "$device" up --login-server="http://$hub:8080" --auth-key="$key" --hostname="$device" \
    --netfilter-mode=off --accept-dns=false > /dev/null || fail "$device did not join"
}
join lab "$(key admin --tags tag:lab)"
join member "$(key member)"
run_in lab python3 -m http.server --bind 0.0.0.0 80 > "$work/lab.log" 2>&1 &

(
  umask 077
  openssl rand -hex 32 > "$work/admin-token"
  key admin --tags tag:exit > "$work/tailscale-auth-key"
)
"${engine}_start" || fail "the recipe did not start"

# One field of the exit node as the member sees it.
exit_node() {
  ts member status --json | python3 -c "import json, sys
peers = (json.load(sys.stdin).get('Peer') or {}).values()
print(next((p['$1'] for p in peers if p['HostName'] == 'exit-proton-ch'), ''))"
}
joined() { grep -q exit-proton-ch <<< "$(hs nodes list)"; }
offered() { [[ "$(exit_node ExitNodeOption)" == True ]]; }
not_offered() { [[ "$(exit_node ExitNodeOption)" != True ]]; }
through_proton() { [[ "$(source_at member "$internet")" == "$tunnel" ]]; }
no_internet() {
  local seen
  seen=$(source_at member "$internet")
  [[ -z "$seen" ]] || fail "$1: the member's traffic left from $seen"
}

sleep 15
! joined || fail "the exit joins the tailnet before Proton is connected"
check "the exit stays off the tailnet until Proton is connected"

# A signed-in session, as '/server login' stores it.
echo '{"uid":"test","accessToken":"test","refreshToken":"test"}' > "$work/session.json"
chmod 0600 "$work/session.json"
"$engine" cp "$work/session.json" "$("${engine}_container"):/var/lib/proton-pack/session.json" > /dev/null 2>&1
until_true 60 offered || fail "the exit is not offered with the tunnel up"
check "the exit is offered once the tunnel is up"

# Direct paths first: the first handshake otherwise retries through the unreachable relay.
direct() { ts member ping --timeout=2s -c 5 "$1" > /dev/null 2>&1; }
exit_ip=$(exit_node TailscaleIPs | tr -d "[]'," | cut -d' ' -f1)
until_true 60 direct "$exit_ip" || fail "no direct path from the member to the exit"
until_true 60 direct "$(ts lab ip -4)" || fail "no direct path from the member to the lab device"
ts member set --exit-node="$exit_ip" --exit-node-allow-lan-access=true
until_true 30 through_proton || fail "internet traffic does not leave through Proton: '$(source_at member "$internet")'"
check "internet traffic leaves through Proton"

# A device using an exit asks that exit's peer API for names.
peer_api=$(exit_node PeerAPIURL | tr -d "[]'," | cut -d' ' -f1)
name_source() {
  run_in member python3 - "$peer_api" "$1" << 'PYTHON'
import base64, socket, sys, urllib.request
query = b"\0\0\1\0\0\1\0\0\0\0\0\0"
for label in sys.argv[2].encode().split(b"."):
    query += bytes([len(label)]) + label
query += b"\0\0\1\0\1"
url = sys.argv[1] + "/dns-query?dns=" + base64.urlsafe_b64encode(query).decode().rstrip("=")
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
print(socket.inet_ntoa(opener.open(url, timeout=5).read()[-4:]))
PYTHON
}
seen=$(name_source healthy.fixture.test) || fail "the exit does not answer DNS"
[[ "$seen" == "$tunnel" ]] || fail "DNS through the exit left from $seen"
check "DNS through the exit leaves through Proton"

tailnet_direct() {
  run_in member curl --noproxy "*" -s -o /dev/null -m 3 "http://$(ts lab ip -4)/" &&
    grep -q "^$(ts member ip -4) " "$work/lab.log"
}
until_true 15 tailnet_direct || fail "the member does not reach a lab device directly"
[[ "$(source_at member "$proton")" == 10.78.0.11 ]] || fail "the member's home LAN traffic is not direct"
check "tailnet and home LAN traffic do not go through Proton"

uplink=$(source_at lab "$internet")
[[ "$uplink" == 10.78.0.* ]] || fail "the test cannot see a leak: the lab uplink does not reach the internet"
# Without its peer the server ignores the exit, like a server that is gone.
peer=$(run_in proton wg show wg0 peers)
run_in proton wg set wg0 peer "$peer" remove
deadline=$((SECONDS + 300))
no_dns_uplink() {
  local probe=$1
  name_source "$probe.fixture.test" >/dev/null 2>&1 || true
  if grep -F "$probe.fixture.test " "$work/proton.log" | grep -qv " $tunnel$"; then
    fail "DNS leaked through the lab uplink: $probe"
  fi
}
probe=0
until not_offered; do
  no_internet "Proton is down"
  no_dns_uplink "outage-$probe"
  probe=$((probe + 1))
  ((SECONDS < deadline)) || fail "the exit is still offered with Proton down"
done
no_internet "the exit is gone"
no_dns_uplink withdrawn
tailnet_direct || fail "the tailnet stopped working with the exit gone"
check "with Proton down nothing leaks through the lab uplink and the exit is withdrawn"

run_in proton wg set wg0 peer "$peer" allowed-ips "$tunnel/32"
until_true 90 through_proton || fail "the exit does not come back with Proton"
check "the exit comes back with Proton"

in_exit ip link del proton0
for _ in 1 2 3; do no_internet "proton0 is gone"; done
no_dns_uplink interface-gone
dropped=$(in_exit iptables-nft -t mangle -L FORWARD -v -x -n | awk '/proton0/ { print $1 }')
((dropped > 0)) || fail "the guard rule dropped nothing"
check "without the tunnel interface the guard drops the traffic"

"${engine}_restart"
until_true 120 through_proton || fail "the exit does not recover when proton-pack restarts alone"
check "the exit recovers when proton-pack restarts"

echo "All ProtonVPN exit checks passed on $engine."
