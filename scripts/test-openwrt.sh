#!/usr/bin/env bash
# The single-quoted commands run inside the containers, where they expand.
# shellcheck disable=SC2016
# The router package end to end (#15): a booted OpenWrt 25.12 x86_64 container (procd, netifd,
# fw4, dnsmasq) installs the package, joins a local Headscale with `ztnet setup`, and is checked
# from both sides: a LAN device reaches and resolves a tailnet device, the tailnet device reaches
# the LAN through the advertised route, the router's own services stay closed to the tailnet, and
# the LAN's normal routing still works. Prints the installed size and tailscaled's memory. Then an
# upgrade keeps the config, `ztnet off` removes the fw4 zone and the names, and removal leaves the
# node key. OpenWrt's own backup and restore brings the router back as the same device.
#
# With a Headquarter agent package (#28), `ztnet setup --hub` is checked too: it needs a token and
# a pinned release, refuses a package that does not match the pin and a router without the RAM or flash, then installs the agent,
# points it at a stand-in hub (scripts/test-linux-hub.py on the internet side), allows
# tailnet.refresh and enrolls it with logs.logread and net.tailnet offered; the agent runs
# `ztnet refresh` for tailnet.refresh, and a second setup keeps the enrollment. Prints the pair's
# installed size and memory.
#
# With proton-pack's OpenWrt files (#49), a second network, guest, is sent through a stand-in
# Proton server (scripts/test-openwrt-proton.py): its internet traffic and DNS use the tunnel,
# the LAN and the tailnet do not, and nothing of it leaves through the WAN while the tunnel is
# down, IPv6 included. Then the same with the LAN as the chosen network, beside tailscaled's rules.
#
#   sudo scripts/test-openwrt.sh <ztnet_<version>_x86_64.apk> <tailscaled for x86_64> <headscale> \
#     [headquarter-agent_<version>_x86_64.apk or ''] [<proton-pack>/apps/openwrt/files <wireguard>]
#
# <wireguard> is a directory with a static `wg` and OpenWrt's netifd script `wireguard.sh`, and,
# only where the kernel has no WireGuard, a static `wireguard-go`.
#
# The tailscaled build runs the tailnet device; headscale is a static Headscale binary
# (go install github.com/juanfont/headscale/cmd/headscale@v0.29.8). The three namespaces are
# joined by veth pairs, not Docker networks, because Docker drops routed traffic to container
# addresses that arrives from another network. Needs root, Docker and /dev/net/tun.
set -euo pipefail

package=${1-}
peer_binary=${2-}
headscale=${3-}
agent=${4-}
proton=${5-}
wireguard=${6-}
if [[ ! -f "$package" || ! -f "$peer_binary" || ! -f "$headscale" || ( -n "$agent" && ! -f "$agent" ) ||
  ( -n "$proton" && ! ( -f "$proton/proton-pack" && -x "$wireguard/wg" && -f "$wireguard/wireguard.sh" ) ) ]]; then
  echo "Usage: $0 <ztnet_<version>_x86_64.apk> <tailscaled> <headscale> [headquarter-agent.apk] [<proton-pack files> <wireguard>]" >&2
  exit 2
fi
[[ $(id -u) -eq 0 ]] || { echo "run as root: the test links the namespaces with veth pairs" >&2; exit 2; }

openwrt=openwrt/rootfs@sha256:4371214a00430820c03d0274a074e6d63fe4575d7624d71c090d00673260d2b5
alpine=alpine@sha256:469c9ea410b9215eaee7976ba6c0639039b444be8e5d638f7abbada189971eb2
run=ztnet-test-$$
work=$(mktemp -d)
hub=
internet=
server=
cleanup() {
  [[ -z "$hub" ]] || kill "$hub" 2> /dev/null || true
  [[ -z "$internet" ]] || kill "$internet" 2> /dev/null || true
  [[ -z "$server" ]] || kill "$server" 2> /dev/null || true
  docker rm -f "$run-router" "$run-net" "$run-lan" "$run-guest" > /dev/null 2>&1 || true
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
# A kernel without IPv6 runs the rest of the test.
ipv6=()
[[ ! -d /proc/sys/net/ipv6 ]] || ipv6=(--sysctl net.ipv6.conf.all.disable_ipv6=0 --sysctl net.ipv6.conf.all.forwarding=1)
tun=("${ipv6[@]}" --cap-add NET_ADMIN --cap-add NET_RAW --device /dev/net/tun --network none)
# The internet side: Headscale and a tailnet device share one namespace.
docker run -d --name "$run-net" "${tun[@]}" -v "$work:/work:ro" "$alpine" sh -c "$(wait_link eth0)
  ip addr add 172.30.0.2/24 dev eth0 && ip link set eth0 up
  mkdir -p /var/lib/headscale /var/run/headscale /var/lib/ts
  /work/headscale serve -c /work/headscale.yaml > /tmp/headscale.log 2>&1 &
  exec /work/tailscaled --state=/var/lib/ts/state --socket=/tmp/ts.sock --tun=tailscale0 > /tmp/ts.log 2>&1" > /dev/null
# The router boots procd once its two links exist. Its ujail needs SYS_ADMIN and mounts that
# seccomp and AppArmor (on Ubuntu hosts) would refuse.
docker create --name "$run-router" "${tun[@]}" --cap-add SYS_ADMIN \
  --security-opt seccomp=unconfined --security-opt apparmor=unconfined \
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
grep -q "this router has no tag" <<< "$(r 'ztnet status 2>&1')" || fail "no warning about a router without a tag"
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
# The router learns of a rename, and dnsmasq rereads its hosts file, a moment later.
resolves() { grep -q "100.64.0.2" <<< "$(docker exec "$run-lan" nslookup "$1.tailnet.example" 2>&1)"; }
for _ in $(seq 10); do
  r 'ztnet refresh'
  resolves renamed && break
  sleep 1
done
resolves renamed || fail "ztnet refresh did not pick up a renamed device"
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
# The verbose lines stay in the log, as ADR-005 and the guide say (#98).
r 'logread -e tailscaled | grep -q "\[v1\] "' || fail "no verbose tailscaled line in logread"

# What a broken-into control server can send (#77): a stand-in answers `tailscale status --json`
# with names that would write into dnsmasq's settings or take over another domain.
r 'mkdir -p /tmp/real && ln -s /usr/sbin/tailscaled /tmp/real/tailscale && mv /usr/sbin/tailscale /tmp/tailscale.link
   printf "#!/bin/sh\ncase \"\$*\" in *status*) exec cat /tmp/fake-status ;; esac\nexec /tmp/real/tailscale \"\$@\"\n" > /usr/sbin/tailscale
   chmod +x /usr/sbin/tailscale'
dns_state() { r 'uci show dhcp; cat /tmp/hosts/ztnet'; }
before=$(dns_state)
outside() { docker exec "$run-lan" nslookup bank.example 2>&1 || true; }
outside_before=$(outside)
refuses() {
  echo "$2" | docker exec -i "$run-router" sh -c 'cat > /tmp/fake-status'
  r 'ztnet apply > /dev/null 2>&1 && ztnet refresh > /dev/null 2>&1' || fail "$1: apply or refresh"
  [[ "$(dns_state)" == "$before" ]] || fail "$1 changed the DNS settings or names: $(dns_state)"
}
# The names the router has now, as nodes of a status, so that only the hostile parts differ.
node=$(r 'cat /tmp/hosts/ztnet' | awk '{ printf "%s\"n%d\":{\"DNSName\":\"%s.\",\"TailscaleIPs\":[\"%s\"]}", sep, NR, $2, $1; sep = "," }')
node="\"Self\":{},\"Peer\":{$node"
refuses "a suffix with a line break" '{"MagicDNSSuffix":"tailnet.example\naddress=/bank.example/100.64.0.2",'"$node"'}}'
refuses "another suffix" '{"MagicDNSSuffix":"bank.example","Self":{"DNSName":"www.bank.example.","TailscaleIPs":["100.64.0.2"]}}'
r 'logread -e ztnet | grep -q "run ztnet setup again"' || fail "no log line for the refused suffix"
refuses "names outside the suffix" '{"MagicDNSSuffix":"tailnet.example",'"$node"',"b":{"DNSName":"bank.example.","TailscaleIPs":["100.64.0.2"]},"c":{"DNSName":"x.tailnet.example\n6.6.6.6 bank.example","TailscaleIPs":["100.64.0.2"]}}}'
refuses "a control server that is away" '{}'
[[ "$(outside)" == "$outside_before" ]] || fail "a name outside the tailnet got another answer: $(outside)"
r 'mv /tmp/tailscale.link /usr/sbin/tailscale && rm -rf /tmp/real /tmp/fake-status'
echo "the control server changes nothing but the names under the tailnet's suffix"

if [[ -n "$agent" ]]; then
  cp "$agent" "$work/agent.apk"
  cp "$agent" "$work/tampered.apk"
  printf x >> "$work/tampered.apk"
  docker cp "$work/agent.apk" "$run-router:/root/"
  docker cp "$work/tampered.apk" "$run-router:/root/"
  put() { docker exec -i "$run-router" sh -c "cat > $1"; }
  echo "$key" | put /root/auth-key
  openssl genpkey -algorithm ed25519 -out "$work/hub.key" 2> /dev/null
  openssl req -new -x509 -key "$work/hub.key" -out "$work/hub.crt" -subj /CN=hub -days 1 2> /dev/null
  encode() { basenc --base64url | tr -d '=\n'; }
  pin=$(openssl pkey -in "$work/hub.key" -pubout -outform DER | openssl dgst -sha256 -binary | encode)
  printf 'hq1.%s.%s.%s\n' "$(head -c 9 /dev/urandom | encode)" "$(head -c 16 /dev/urandom | encode)" \
    "$pin" | put /root/token
  setup_hub() { r "ztnet setup --login-server http://172.30.0.2:8080 --auth-key-file /root/auth-key $1"; }

  answer=$(setup_hub '--hub 172.30.0.2:1' 2>&1) && fail "setup took --hub without a token"
  grep -q "go together" <<< "$answer" || fail "unexpected answer: $answer"
  answer=$(setup_hub '--hub 172.30.0.2:1 --enroll-token-file /root/token' 2>&1) &&
    fail "setup took --hub without a pinned release"
  grep -q "names no Headquarter agent release yet" <<< "$answer" || fail "unexpected answer: $answer"
  printf 'version=0.0.0\nsha256_x86_64=%s\n' "$(sha256sum "$agent" | cut -d' ' -f1)" |
    put /usr/share/ztnet/headquarter-agent.pin
  answer=$(setup_hub '--hub 172.30.0.2:1 --enroll-token-file /root/token --agent-package /root/tampered.apk' 2>&1) &&
    fail "setup installed an agent package that does not match the pin"
  grep -q "does not match the pinned release" <<< "$answer" || fail "unexpected answer: $answer"
  # A router with 64 MB of RAM, then one with 1 MiB of flash left.
  try_agent='--hub 172.30.0.2:1 --enroll-token-file /root/token --agent-package /root/agent.apk'
  r 'echo "MemTotal:          59000 kB" > /tmp/meminfo && mount --bind /tmp/meminfo /proc/meminfo'
  answer=$(setup_hub "$try_agent" 2>&1) && fail "setup installed the agent on a 64 MB router"
  grep -q "59000 KiB of RAM" <<< "$answer" || fail "unexpected answer: $answer"
  r 'umount /proc/meminfo && mv /bin/df /bin/df.real &&
    printf "#!/bin/sh\necho header\necho overlay 9000 7976 1024 89%% /\n" > /bin/df && chmod +x /bin/df'
  answer=$(setup_hub "$try_agent" 2>&1) && fail "setup installed the agent on a full router"
  grep -q "1024 KiB of flash free" <<< "$answer" || fail "unexpected answer: $answer"
  r 'mv /bin/df.real /bin/df'
  r 'apk info -e headquarter-agent > /dev/null' && fail "a refused agent was installed"

  port=$((20000 + RANDOM % 20000))
  nsenter -t "$(pid net)" -n python3 -I "$(dirname "$0")/test-linux-hub.py" -- "$port" "$work/hub.crt" \
    "$work/hub.key" "$pin" "$work/enroll.json" 172.30.0.2 2> "$work/hub.log" &
  hub=$!
  sleep 1
  setup_hub "--hub 172.30.0.2:$port --enroll-token-file - --agent-package /root/agent.apk < /root/token" ||
    fail "setup with --hub; hub: $(cat "$work/hub.log")"
  r 'grep -qx headquarter-agent /etc/apk/world' || fail "the agent stays pinned to the installed file: $(r 'cat /etc/apk/world')"
  [ "$(r 'uci get headquarter-agent.agent.hub')" = "172.30.0.2:$port" ] || fail "the agent config names no hub"
  [ "$(r 'uci get headquarter-agent.agent.capability')" = tailnet.refresh ] || fail "tailnet.refresh not allowed"
  r '[ -s /etc/headquarter-agent/state.json ] && ls /etc/rc.d/S99headquarter-agent > /dev/null' ||
    fail "the agent is not enrolled and enabled"
  python3 -I - "$work/enroll.json" << 'PYTHON' || fail "the enrollment policy lacks a source"
import json, sys
policy = json.load(open(sys.argv[1]))["policy"]
for field in ("logs.logread", "net.tailnet"):
    if field not in policy["fields"]:
        sys.exit(f"{field} is not in the device policy: {policy}")
if "tailnet.refresh" not in policy["capabilities"]:
    sys.exit(f"tailnet.refresh is not in the device policy: {policy}")
PYTHON
  hs nodes rename --identifier 2 again > /dev/null
  for _ in $(seq 10); do
    grep -qx '{"outcome":"applied"}' <<< "$(r 'headquarter-agent apply tailnet.refresh "{}"' 2> /dev/null)" ||
      fail "the agent did not run tailnet.refresh"
    resolves again && break
    sleep 1
  done
  resolves again || fail "tailnet.refresh did not pick up a renamed device"
  grep -q "already enrolled" <<< "$(setup_hub "--hub 172.30.0.2:$port --enroll-token-file /root/token")" ||
    fail "a second setup enrolled again"
  echo "setup --hub installs, configures and enrolls the pinned agent; tailnet.refresh runs ztnet refresh"
  echo "installed: ztnet $(r 'apk info -s ztnet 2> /dev/null | sed -n 2p'), agent $(r 'apk info -s headquarter-agent 2> /dev/null | sed -n 2p')"
  sleep 5
  r 'pid=$(pidof headquarter-agent); echo "agent memory: $(grep -E "VmRSS|VmHWM" /proc/$pid/status | tr -s " \t" " " | tr "\n" " ")"' ||
    true
fi

if [[ -n "$proton" ]]; then
  # The guest network, open to the WAN like any other, so a leak would show. Its zone takes no input,
  # so IPv6 needs the ICMPv6 rule to find the router at all.
  docker run -d --name "$run-guest" --cap-add NET_ADMIN "${ipv6[@]}" --network none \
    "$alpine" sh -c "$(wait_link eth0)
    ip addr add 192.168.60.10/24 dev eth0 && ip link set eth0 up
    ip route add default via 192.168.60.1
    ip -6 addr add fd00:60::10/64 dev eth0 && ip -6 route add default via fd00:60::1
    echo nameserver 192.168.60.1 > /etc/resolv.conf
    exec sleep infinity" > /dev/null
  link router guest g eth2 eth0
  docker exec -i "$run-router" uci batch > /dev/null << 'UCI'
set network.guest=interface
set network.guest.device=eth2
set network.guest.proto=static
set network.guest.ipaddr=192.168.60.1/24
add_list network.guest.ip6addr=fd00:60::1/64
add_list network.wan.ip6addr=fd00:30::10/64
set network.wan.ip6gw=fd00:30::2
set firewall.guest=zone
set firewall.guest.name=guest
add_list firewall.guest.network=guest
set firewall.guest.input=REJECT
set firewall.guest.output=ACCEPT
set firewall.guest.forward=REJECT
set firewall.guest_wan=forwarding
set firewall.guest_wan.src=guest
set firewall.guest_wan.dest=wan
set firewall.guest_nd=rule
set firewall.guest_nd.src=guest
set firewall.guest_nd.family=ipv6
set firewall.guest_nd.proto=icmp
set firewall.guest_nd.target=ACCEPT
commit
UCI
  r '/etc/init.d/network reload && /etc/init.d/firewall reload' > /dev/null 2>&1

  # ProtonVPN and the internet on the internet side: 203.0.113.2 and 2001:db8::2 answer with the
  # address a request came from, so the WAN's address means a leak.
  n() { nsenter -t "$(pid net)" -n "$@"; }
  wg="$wireguard/wg"
  (umask 077 && "$wg" genkey > "$work/proton.key")
  if [[ -x "$wireguard/wireguard-go" ]]; then
    nsenter -t "$(pid net)" -n "$wireguard/wireguard-go" -f wg0 > /dev/null 2>&1 &
    server=$!
    for _ in $(seq 20); do ! n ip link show wg0 > /dev/null 2>&1 || break; sleep 0.2; done
    docker cp "$wireguard/wireguard-go" "$run-router:/usr/bin/wireguard-go"
  else
    n ip link add wg0 type wireguard
  fi
  n "$wg" set wg0 listen-port 51820 private-key "$work/proton.key"
  n ip addr add 10.2.0.1/24 dev wg0
  n ip link set wg0 up
  n ip addr add 203.0.113.2/32 dev lo
  if [[ ${#ipv6[@]} -gt 0 ]]; then
    n ip -6 addr add fd00:30::2/64 dev eth0 nodad
    n ip -6 route add fd00:60::/64 via fd00:30::10
    n ip -6 addr add 2001:db8::2/128 dev lo
  fi
  nsenter -t "$(pid net)" -n python3 -I "$(dirname "$0")/test-openwrt-proton.py" 172.30.0.2 router-token \
    "$("$wg" pubkey < "$work/proton.key")" &
  internet=$!
  source_of() { docker exec "$run-$1" wget -qO- -T 2 "http://$2/" 2> /dev/null || true; }
  name_of() { docker exec "$run-$1" nslookup -type=a example.com 2> /dev/null | sed -n 's/^Address: //p' || true; }
  # reaches <network> <address> <expected source>: within a minute, the address sees that source.
  reaches() {
    local end=$((SECONDS + 60)) seen
    until seen=$(source_of "$1" "$2") && [[ "$seen" == "$3" ]]; do
      ((SECONDS < end)) ||
        fail "$1 reaches $2 from '$seen', not $3: $(r 'ip rule; ip route show table 1000; ip -6 rule; ip -6 addr; ip -6 route; ip -6 neigh; proton-pack status' 2>&1)"
      sleep 1
    done
  }
  leaves() { reaches "$1" 203.0.113.2 "$2"; }
  no_leak() {
    local seen
    for _ in 1 2 3; do
      seen="$(source_of guest 203.0.113.2)$(source_of guest '[2001:db8::2]')$(name_of guest)"
      [[ -z "$seen" ]] || fail "$1: the guest network reached $seen"
    done
  }
  leaves guest 172.30.0.10
  # The test must be able to see an IPv6 leak.
  [[ ${#ipv6[@]} -eq 0 ]] || reaches guest '[2001:db8::2]' fd00:60::10

  # As proton-pack's README installs it without the SDK.
  docker cp "$wireguard/wg" "$run-router:/usr/bin/wg"
  docker cp "$wireguard/wireguard.sh" "$run-router:/lib/netifd/proto/wireguard.sh"
  docker cp "$proton/proton-pack" "$run-router:/usr/sbin/proton-pack"
  docker cp "$proton/proton-pack.config" "$run-router:/etc/config/proton-pack"
  docker cp "$proton/proton-pack.init" "$run-router:/etc/init.d/proton-pack"
  docker cp "$proton/proton-pack.defaults" "$run-router:/root/90-proton-pack"
  [[ ! -x "$wireguard/wireguard-go" ]] ||
    r "sed -i 's/ip link add dev \(.*\) type wireguard/wireguard-go \1/' /lib/netifd/proto/wireguard.sh"
  r 'chmod +x /usr/bin/wg /lib/netifd/proto/wireguard.sh /usr/sbin/proton-pack /etc/init.d/proton-pack
     chown -R 0:0 /usr/sbin/proton-pack /etc/config/proton-pack /etc/init.d/proton-pack
     sh /root/90-proton-pack && /etc/init.d/network restart' > /dev/null 2>&1 || fail "proton-pack install"
  for _ in $(seq 30); do lan_up && break; sleep 1; done
  leaves guest 172.30.0.10
  peer=$(r 'proton-pack key')
  n "$wg" set wg0 peer "$peer" allowed-ips 10.2.0.2/32
  r 'uci set proton-pack.main.broker=http://172.30.0.2:3000
     uci set proton-pack.main.token=router-token
     uci set proton-pack.main.source=guest
     uci set proton-pack.main.enabled=1
     uci commit proton-pack
     /etc/init.d/proton-pack enable && /etc/init.d/proton-pack start' > /dev/null 2>&1 || fail "proton-pack start"
  leaves guest 10.2.0.2
  [[ "$(name_of guest)" == 10.2.0.2 ]] || fail "guest DNS did not use the tunnel: '$(name_of guest)'"
  [[ -z "$(source_of guest '[2001:db8::2]')" ]] || fail "the guest network's IPv6 leaves through the WAN"
  leaves lan 172.30.0.10
  reaches lan 100.64.0.2 100.64.0.1
  echo "the chosen network and its DNS leave through Proton; the LAN and the tailnet do not"
  r 'for pid in $(pgrep -f "proton-pack watch"); do echo "proton-pack memory: $(grep -E "VmRSS|RssAnon" /proc/$pid/status | tr -s " \t" " " | tr "\n" " ")"; done'

  n "$wg" set wg0 peer "$peer" remove
  no_leak "Proton does not answer"
  r 'ifdown proton'
  no_leak "the tunnel interface is down"
  r '/etc/init.d/proton-pack stop && /etc/init.d/network reload && /etc/init.d/firewall reload' > /dev/null 2>&1
  no_leak "proton-pack is stopped"
  leaves lan 172.30.0.10
  echo "with the tunnel down nothing of the chosen network leaves through the WAN"

  # The default choice, the whole LAN, whose devices also use the tailnet.
  n "$wg" set wg0 peer "$peer" allowed-ips 10.2.0.2/32
  r 'uci set proton-pack.main.source=lan && uci commit proton-pack && ifup proton && /etc/init.d/proton-pack start' \
    > /dev/null 2>&1
  leaves lan 10.2.0.2
  leaves guest 172.30.0.10
  reaches lan 100.64.0.2 100.64.0.1
  docker exec "$run-net" ping -c 2 -W 2 192.168.50.10 > /dev/null || fail "the tailnet does not reach the LAN beside Proton"
  r 'uci set proton-pack.main.enabled=0 && uci commit proton-pack && /etc/init.d/proton-pack restart' > /dev/null 2>&1
  leaves lan 172.30.0.10
  r 'uci show network; uci show firewall' | grep protonpack_ | grep -v protonpack_server && fail "turning it off left settings"
  echo "with the LAN chosen, the tailnet still bypasses Proton; turning it off restores the WAN"
fi

r 'pid=$(pidof tailscaled); echo "tailscaled memory: $(grep -E "VmRSS|VmHWM|RssAnon" /proc/$pid/status | tr -s " \t" " " | tr "\n" " ")"'

# OpenWrt's own backup carries the settings and the node key (#52): after a wipe and a restore the
# router is the same tailnet device with the same settings. Docker's own /etc/hosts mount is in the
# way of a restore, which a router does not have.
r 'uci set ztnet.main.names_refresh=7 && uci commit ztnet && sysupgrade -b /tmp/backup.tar.gz' > /dev/null 2>&1 ||
  fail "sysupgrade -b"
r 'umount /etc/hosts; /etc/init.d/ztnet stop; rm -rf /etc/ztnet /etc/config/ztnet; sysupgrade -r /tmp/backup.tar.gz' > /dev/null 2>&1 ||
  fail "sysupgrade -r"
[ "$(r 'uci get ztnet.main.names_refresh')" = 7 ] || fail "the backup lost the settings"
r '/etc/init.d/ztnet start'
for _ in $(seq 30); do r '[ "$(tailscale ip -4 2> /dev/null)" = 100.64.0.1 ]' && break; sleep 1; done
r '[ "$(tailscale ip -4)" = 100.64.0.1 ] && tailscale status > /dev/null' || fail "the restored router is not the same device"
echo "OpenWrt's backup restores the settings and the node key"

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
