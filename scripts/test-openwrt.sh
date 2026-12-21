#!/usr/bin/env bash
# The single-quoted commands run inside the containers, where they expand.
# shellcheck disable=SC2016
# The router package end to end (#15): a booted OpenWrt 25.12 x86_64 container (procd, netifd,
# fw4, dnsmasq) installs the package, joins a local Headscale with `ztnet setup`, and is checked
# from both sides: a LAN device reaches and resolves a tailnet device, the tailnet device reaches
# the LAN through the advertised route, the router's own services stay closed to the tailnet, and
# the LAN's normal routing still works. Prints the installed size and tailscaled's memory. Then an
# upgrade keeps the config, `ztnet off` removes the fw4 zone and the names, and removal leaves the
# node key.
#
#   sudo scripts/test-openwrt.sh <ztnet_<version>_x86_64.apk> <tailscaled for x86_64> <headscale>
#
# The tailscaled build runs the tailnet device; headscale is a static Headscale binary
# (go install github.com/juanfont/headscale/cmd/headscale@v0.29.8). The three namespaces are
# joined by veth pairs, not Docker networks, because Docker drops routed traffic to container
# addresses that arrives from another network. Needs root, Docker and /dev/net/tun.
set -euo pipefail

package=${1-}
peer_binary=${2-}
headscale=${3-}
if [[ ! -f "$package" || ! -f "$peer_binary" || ! -f "$headscale" ]]; then
  echo "Usage: $0 <ztnet_<version>_x86_64.apk> <tailscaled> <headscale>" >&2
  exit 2
fi
[[ $(id -u) -eq 0 ]] || { echo "run as root: the test links the namespaces with veth pairs" >&2; exit 2; }

openwrt=openwrt/rootfs@sha256:4371214a00430820c03d0274a074e6d63fe4575d7624d71c090d00673260d2b5
alpine=alpine@sha256:469c9ea410b9215eaee7976ba6c0639039b444be8e5d638f7abbada189971eb2
run=ztnet-test-$$
work=$(mktemp -d)
cleanup() {
  docker rm -f "$run-router" "$run-net" "$run-lan" > /dev/null 2>&1 || true
  rm -rf -- "$work"
}
trap cleanup EXIT
fail() {
  echo "FAIL: $*" >&2
  docker exec "$run-router" logread 2> /dev/null | tail -n 40 >&2 || true
  exit 1
}

cp "$package" "$work/ztnet.apk"
cp "$peer_binary" "$work/tailscaled"
cp "$headscale" "$work/headscale"
chmod 0755 "$work/tailscaled" "$work/headscale"

# kmod-tun ships with the router's kernel, which a container does not have.
docker run --rm --network none -v "$work:/work" "$alpine" sh -c \
  'mkdir /empty && apk mkpkg --info name:kmod-tun --info version:0-r0 --info arch:x86_64 \
     --info "description:stand-in" --files /empty --output /work/kmod-tun.apk'

cat > "$work/headscale.yaml" << 'YAML'
server_url: http://172.30.0.2:8080
listen_addr: 172.30.0.2:8080
metrics_listen_addr: 127.0.0.1:9090
grpc_listen_addr: 127.0.0.1:50443
noise:
  private_key_path: /var/lib/headscale/noise_private.key
prefixes:
  v4: 100.64.0.0/10
  v6: fd7a:115c:a1e0::/48
  allocation: sequential
derp:
  server:
    enabled: false
  urls: []
  paths: [/work/derp.yaml]
  auto_update_enabled: false
database:
  type: sqlite
  sqlite:
    path: /var/lib/headscale/db.sqlite
dns:
  magic_dns: true
  base_domain: tailnet.example
  override_local_dns: false
unix_socket: /var/run/headscale/headscale.sock
YAML
# Headscale needs a relay map; this relay is unreachable, so peers connect directly.
cat > "$work/derp.yaml" << 'YAML'
regions:
  900:
    regionid: 900
    regioncode: none
    regionname: Unreachable
    nodes:
      - name: 900a
        regionid: 900
        hostname: derp.invalid
        ipv4: 192.0.2.1
        stunport: -1
        derpport: 443
YAML
cat > "$work/network" << 'UCI'
config interface 'loopback'
	option device 'lo'
	option proto 'static'
	option ipaddr '127.0.0.1/8'

config interface 'lan'
	option device 'eth1'
	option proto 'static'
	option ipaddr '192.168.50.1/24'

config interface 'wan'
	option device 'eth0'
	option proto 'static'
	option ipaddr '172.30.0.10/24'
	option gateway '172.30.0.2'
UCI

wait_link() { echo "while ! [ -e /sys/class/net/$1 ]; do sleep 0.2; done"; }
tun=(--cap-add NET_ADMIN --cap-add NET_RAW --device /dev/net/tun --network none)
# The internet side: Headscale and a tailnet device share one namespace.
docker run -d --name "$run-net" "${tun[@]}" -v "$work:/work:ro" "$alpine" sh -c "$(wait_link eth0)
  ip addr add 172.30.0.2/24 dev eth0 && ip link set eth0 up
  mkdir -p /var/lib/headscale /var/run/headscale /var/lib/ts
  /work/headscale serve -c /work/headscale.yaml > /tmp/headscale.log 2>&1 &
  exec /work/tailscaled --state=/var/lib/ts/state --socket=/tmp/ts.sock --tun=tailscale0 > /tmp/ts.log 2>&1" > /dev/null
# The router boots procd once its two links exist. Its ujail needs SYS_ADMIN and mounts that
# seccomp and AppArmor (on Ubuntu hosts) would refuse.
docker create --name "$run-router" "${tun[@]}" --cap-add SYS_ADMIN --security-opt seccomp=unconfined --security-opt apparmor=unconfined \
  "$openwrt" sh -c "$(wait_link eth1); exec /sbin/init" > /dev/null
docker cp "$work/network" "$run-router:/etc/config/network"
docker start "$run-router" > /dev/null
docker run -d --name "$run-lan" --cap-add NET_ADMIN --network none "$alpine" sh -c "$(wait_link eth0)
  ip addr add 192.168.50.10/24 dev eth0 && ip link set eth0 up
  ip route add default via 192.168.50.1
  echo nameserver 192.168.50.1 > /etc/resolv.conf
  exec sleep infinity" > /dev/null

pid() { docker inspect -f '{{.State.Pid}}' "$run-$1"; }
link() {
  ip link add "zt$$a$3" netns "$(pid "$1")" type veth peer name "zt$$b$3" netns "$(pid "$2")"
  nsenter -t "$(pid "$1")" -n ip link set "zt$$a$3" name "$4"
  nsenter -t "$(pid "$2")" -n ip link set "zt$$b$3" name "$5"
}
link net router w eth0 eth0
link router lan l eth1 eth0

r() { docker exec "$run-router" sh -c "$1"; }
hs() { docker exec "$run-net" /work/headscale -c /work/headscale.yaml "$@"; }
lan_up() { grep -q '"up": true' <<< "$(r 'ubus call network.interface.lan status' 2> /dev/null)"; }
for _ in $(seq 60); do lan_up && break; sleep 1; done
lan_up || fail "the router did not boot"

docker cp "$work/kmod-tun.apk" "$run-router:/root/"
docker cp "$work/ztnet.apk" "$run-router:/root/"
r 'apk add --allow-untrusted --no-network /root/kmod-tun.apk /root/ztnet.apk > /dev/null 2>&1' || fail "apk add"
r '[ -x /usr/sbin/tailscaled ] && [ -x /usr/sbin/ztnet ] && [ "$(readlink /usr/sbin/tailscale)" = tailscaled ]' ||
  fail "files"
r 'ls -l /etc/config/ztnet | grep -q "^-rw------- "' || fail "config mode"
r '[ -f /lib/upgrade/keep.d/ztnet ] && ls /etc/rc.d/S90ztnet > /dev/null' || fail "keep.d or service not enabled"
r 'pidof tailscaled > /dev/null' && fail "tailscaled started before setup"
echo "installed: $(r 'apk info -s ztnet 2> /dev/null | sed -n 2p')"

hs users create lab > /dev/null
key=$(hs preauthkeys create --user 1 --reusable --expiration 1h | tail -n 1)
echo "$key" | docker exec -i "$run-router" ztnet setup --login-server http://172.30.0.2:8080 --auth-key-file - ||
  fail "ztnet setup"
r 'ps w | grep -v grep | grep -q -- "--auth-key"' && fail "the key is in a process list"
docker exec "$run-net" sh -c "ln -sf /work/tailscaled /usr/local/bin/tailscale && tailscale --socket=/tmp/ts.sock up \
  --login-server=http://172.30.0.2:8080 --auth-key=$key --hostname=peer --accept-routes > /dev/null 2>&1" ||
  fail "the tailnet device did not join"
grep -q 192.168.50.0/24 <<< "$(hs nodes list-routes)" || fail "the LAN route is not advertised"
hs nodes approve-routes --identifier 1 --routes 192.168.50.0/24 > /dev/null

# Netfilter stays with fw4: tailscaled adds no table of its own.
[ "$(r 'nft list tables')" = "table inet fw4" ] || fail "tables besides fw4: $(r 'nft list tables')"
r 'uci show firewall | grep -q "name=.ztnet."' || fail "no ztnet zone"

# The first WireGuard handshake retries through the unreachable relay before going direct.
for _ in $(seq 40); do
  docker exec "$run-lan" ping -c 1 -W 1 100.64.0.2 > /dev/null 2>&1 && break
done
docker exec "$run-lan" ping -c 2 -W 2 100.64.0.2 > /dev/null || fail "LAN device cannot reach the tailnet device"
for _ in $(seq 20); do
  docker exec "$run-net" ping -c 1 -W 1 192.168.50.10 > /dev/null 2>&1 && break
done
docker exec "$run-net" ping -c 2 -W 2 192.168.50.10 > /dev/null || fail "tailnet device cannot reach the LAN"
docker exec "$run-net" ping -c 2 -W 2 100.64.0.1 > /dev/null 2>&1 && fail "the router answers the tailnet"
docker exec "$run-lan" ping -c 2 -W 2 172.30.0.2 > /dev/null || fail "LAN to the internet side (normal routing)"
r 'ztnet apply > /dev/null 2>&1' || fail "ztnet apply"
# `ztnet apply` returns while procd still restarts dnsmasq, which refuses queries until it is up.
for _ in $(seq 20); do
  answer=$(docker exec "$run-lan" nslookup peer.tailnet.example 2>&1 || true)
  grep -q "100.64.0.2" <<< "$answer" && break
  sleep 1
done
grep -q "100.64.0.2" <<< "$answer" || fail "LAN device cannot resolve the tailnet name: $answer"
docker exec "$run-lan" nslookup unknown.tailnet.example > /dev/null 2>&1 &&
  fail "an unknown tailnet name resolved"
hs nodes rename --identifier 2 renamed > /dev/null
sleep 3
r 'ztnet refresh'
grep -q "100.64.0.2" <<< "$(docker exec "$run-lan" nslookup renamed.tailnet.example 2>&1)" ||
  fail "ztnet refresh did not pick up a renamed device"
grep -q '^-rw-r--r-- ' <<< "$(r 'ls -l /tmp/hosts/ztnet')" || fail "hosts file mode"
# After a reboot /tmp is empty: the service brings the names back without help. (A container
# restart would lose the veth links, so the test empties /tmp/hosts and restarts the service.)
r 'rm /tmp/hosts/ztnet && killall -HUP dnsmasq && /etc/init.d/ztnet restart'
for _ in $(seq 60); do
  grep -q "100.64.0.2" <<< "$(docker exec "$run-lan" nslookup renamed.tailnet.example 2>&1)" && break
  sleep 1
done
grep -q "100.64.0.2" <<< "$(docker exec "$run-lan" nslookup renamed.tailnet.example 2>&1)" ||
  fail "tailnet names missing after a reboot"
for _ in $(seq 40); do
  docker exec "$run-lan" ping -c 1 -W 1 100.64.0.2 > /dev/null 2>&1 && break
done
docker exec "$run-lan" ping -c 2 -W 2 100.64.0.2 > /dev/null || fail "LAN cannot reach the tailnet after a restart"
echo "LAN reaches and resolves the tailnet; the tailnet reaches the LAN; normal routing works; a restart restores the names"

r 'pid=$(pidof tailscaled); echo "tailscaled memory: $(grep -E "VmRSS|VmHWM|RssAnon" /proc/$pid/status | tr -s " \t" " " | tr "\n" " ")"'

# An upgrade (the same package again) keeps the config; off undoes the router changes.
r 'uci set ztnet.main.router_access=1 && uci commit ztnet'
r 'apk fix --allow-untrusted --no-network --reinstall ztnet > /dev/null 2>&1' || true
[ "$(r 'uci get ztnet.main.router_access')" = 1 ] || fail "upgrade lost the config"
r 'ztnet off'
r 'uci show firewall | grep -q "ztnet"' && fail "off left the fw4 zone"
r 'uci show dhcp | grep -q "tailnet.example"' && fail "off left the names"
r 'pidof tailscaled > /dev/null' && fail "off left tailscaled running"
r 'apk del ztnet > /dev/null 2>&1' || fail "apk del"
r '[ -e /usr/sbin/tailscaled ]' && fail "binary left after removal"
r '[ -f /etc/ztnet/tailscaled.state ]' || fail "removal deleted the node key"
echo "OpenWrt router checks passed"
