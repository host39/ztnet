#!/usr/bin/env bash
# Checks Pause At Home on Linux (#13, ADR-008).
#
# - `ztnet trusted step` makes the decisions in spec/trusted/vectors.json, which the Android
#   code (apps/apk/libtailscale/trusted) checks too;
# - in network namespaces, with stand-ins for tailscale, ip, nmcli and logger and a TLS server as
#   the router:
#   pause on the trusted network, resume on leaving, a manual `ztnet down` that stays down,
#   `ztnet up` at home, which waits there, a copied Wi-Fi name without the router's key, a tunnel
#   route to the home router from a foreign network, turning
#   the setting off, which connects at home, and `home exit`, which only turns the exit node off at home, and the changes kept for Activity.
#
#   scripts/test-trusted.sh --vectors-only   # no root needed (make test)
#   sudo scripts/test-trusted.sh             # everything (CI)
#
# Needs jq, openssl, curl and iproute2; the full run needs root for the namespaces and the lock in
# /run. A stand-in curl answers for tailscaled's local API and passes the router check on.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ztnet="$ROOT/apps/linux/ztnet"

fails=0
check() {
  if [[ "$2" == "$3" ]]; then
    echo "ok   $1"
  else
    echo "FAIL $1: got [$2], want [$3]" >&2
    fails=$((fails + 1))
  fi
}

count=$(jq '.cases | length' "$ROOT/spec/trusted/vectors.json")
[[ "$count" -gt 0 ]] || { echo "no vectors" >&2; exit 1; }
for ((i = 0; i < count; i++)); do
  mapfile -t v < <(jq -r --argjson i "$i" '.cases[$i] |
    .name, (.state.paused // ""), .event.kind,
    (if .event.enabled then "yes" else "no" end), .event.current,
    (if .event.running then "yes" else "no" end),
    ((.expect.state.paused // "") + "\t" + .expect.action)' \
    "$ROOT/spec/trusted/vectors.json")
  check "${v[0]}" "$(bash "$ztnet" trusted step "${v[@]:1:5}")" "${v[6]}"
done

if [[ "${1-}" == --vectors-only ]]; then
  [[ $fails -eq 0 ]] || exit 1
  exit 0
fi
[[ $EUID -eq 0 ]] || { echo "Run as root, or pass --vectors-only" >&2; exit 2; }

work=$(mktemp -d)
servers=()
cleanup() {
  for pid in "${servers[@]}"; do kill "$pid" 2> /dev/null || true; done
  for namespace in zt-me zt-home zt-cafe; do ip netns del "$namespace" 2> /dev/null || true; done
  rm -rf -- "$work"
}
trap cleanup EXIT
mkdir -p "$work/bin" "$work/state"

# This machine, with Wi-Fi to home and a cable to a foreign network.
for namespace in zt-me zt-home zt-cafe; do
  ip netns add "$namespace"
  ip -n "$namespace" link set lo up
done
link() {
  ip link add "$1" netns zt-me type veth peer name net0 netns "$2"
  ip -n zt-me addr add "$3.2/24" dev "$1"
  ip -n "$2" addr add "$3.1/24" dev net0
  ip -n zt-me link set "$1" up
  ip -n "$2" link set net0 up
}
link wlan0 zt-home 10.9.0
link eth0 zt-cafe 10.7.0
ip -n zt-me route add default via 10.9.0.1 dev wlan0 metric 100
ip -n zt-me route add default via 10.7.0.1 dev eth0 metric 200
real_curl=$(command -v curl)

cat > "$work/bin/tailscale" <<STUB
#!/usr/bin/env bash
case "\$1" in
  status)
    exit_status=''
    [[ "\$(cat "$work/exit")" == on ]] && exit_status=', "ExitNodeStatus": {"Online": true}'
    printf '{"BackendState": "%s"%s}\n' "\$(cat "$work/backend")" "\$exit_status"
    ;;
  up) echo Running > "$work/backend" ;;
  down) echo Stopped > "$work/backend" ;;
esac
STUB
cat > "$work/bin/ip" <<STUB
#!/usr/bin/env bash
[[ -s "$work/dev" ]] && echo "default via 10.9.0.1 dev \$(cat "$work/dev") proto dhcp metric 600"
exit 0
STUB
cat > "$work/bin/nmcli" <<STUB
#!/usr/bin/env bash
case "\$*" in
  "-e no -g GENERAL.CONNECTION device show wlan0") echo wifi-profile ;;
  "-e no -g 802-11-wireless.ssid connection show id wifi-profile") cat "$work/ssid" ;;
esac
STUB
cat > "$work/bin/curl" <<STUB
#!/usr/bin/env bash
case "\$*" in
  *localapi/v0/prefs*) printf '{"InternalExitNodePrior": "%s"}\n' "\$(cat "$work/prior")" ;;
  *set-use-exit-node-enabled?enabled=true*) echo on > "$work/exit" ;;
  *set-use-exit-node-enabled?enabled=false*) echo off > "$work/exit" ;;
  *--write-out*) exec "$real_curl" "\$@" ;;
  *) exit 1 ;;
esac
STUB
printf '#!/bin/sh\n' > "$work/bin/logger"
chmod +x "$work/bin/"*

serve() {
  local name=$1 port=$2
  openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 1 -subj "/CN=$name" \
    -keyout "$work/$name.key" -out "$work/$name.crt" 2> /dev/null
  ip netns exec zt-home openssl s_server -quiet -www -accept "10.9.0.1:$port" -cert "$work/$name.crt" \
    -key "$work/$name.key" > /dev/null 2>&1 &
  servers+=($!)
}
serve router 18443
serve copycat 18444
sleep 1

z() {
  ip netns exec zt-me env PATH="$work/bin:$PATH" ZTNET_STATE_DIR="$work/state" bash "$ztnet" "$@"
}
on_wifi() { echo wlan0 > "$work/dev"; echo "$1" > "$work/ssid"; }
state() { tr '\n' ' ' < "$work/state/trusted-state"; }
backend() { cat "$work/backend"; }

echo Running > "$work/backend"
echo off > "$work/exit"
echo n1 > "$work/prior"
on_wifi Lab39
z trusted add Home --check 10.9.0.1:18443 > /dev/null
check "adding the current network pauses a running tunnel" "$(backend)" Stopped
check "and remembers the pause" "$(state)" "paused=Home "
check "the list holds the Wi-Fi name and the pin" "$(cut -f 1,2,3 "$work/state/trusted-networks")" \
  "Home	Lab39	10.9.0.1:18443"

on_wifi Cafe
z trusted check
check "leaving resumes" "$(backend)" Running
check "and forgets the pause" "$(state)" "paused= "

: > "$work/dev"
on_wifi Lab39
z trusted check
check "back home pauses again" "$(backend)" Stopped

z up > /dev/null
check "ztnet up at home stays paused" "$(backend) $(state)" "Stopped paused=Home "
echo Running > "$work/backend"
z trusted check
check "a plain tailscale up at home pauses again" "$(backend) $(state)" "Stopped paused=Home "

z trusted off
check "Pause At Home off connects at home" "$(backend)" Running
z down
z trusted on
z trusted off
on_wifi Cafe
z trusted check
check "neither the setting nor leaving turns on what the member turned off" "$(backend)" Stopped
on_wifi Lab39
z up
check "with the setting off, ztnet up connects at home" "$(backend)" Running
z down
z trusted on
check "ztnet up from off waits at home" "$(z up)" \
  "ztnet: on, and paused on Home until you leave (ztnet trusted off connects here)"
check "without starting the tunnel" "$(backend)" Stopped
on_wifi Cafe
z trusted check
check "and connects on leaving" "$(backend)" Running
on_wifi Lab39
z trusted check
z down
on_wifi Cafe
z trusted check
check "ztnet down stays down after leaving" "$(backend)" Stopped

z up
z trusted remove Home
z trusted add Home --check 10.9.0.1:18443 > /dev/null
check "re-adding at a cafe changes the Wi-Fi name" "$(cut -f 2 "$work/state/trusted-networks")" Cafe
z trusted remove Home
on_wifi Lab39
z trusted add Home --check 10.9.0.1:18443 > /dev/null
on_wifi Cafe
z trusted check
sed -i 's/18443/18444/' "$work/state/trusted-networks"
on_wifi Lab39
z trusted check
check "a copied Wi-Fi name without the router's key is not trusted" "$(backend)" Running
sed -i 's/18444/18443/' "$work/state/trusted-networks"

# A tunnel carries a route to the home router: the check still asks on the network around it.
z trusted check
z trusted off
z up
ip link add tailscale0 netns zt-me type veth peer name tun0 netns zt-home
ip -n zt-me addr add 10.8.0.2/24 dev tailscale0
ip -n zt-home addr add 10.8.0.1/24 dev tun0
ip -n zt-me link set tailscale0 up
ip -n zt-home link set tun0 up
ip -n zt-me route add 10.9.0.1/32 via 10.8.0.1 dev tailscale0
echo eth0 > "$work/dev"
z trusted on
check "a route through the tunnel does not make a foreign network home" "$(backend)" Running
ip -n zt-me link del tailscale0
on_wifi Lab39

z trusted check
check "the real router pauses" "$(backend)" Stopped
z trusted off
check "turning the setting off resumes" "$(backend)" Running
z trusted check
check "and nothing pauses while it is off" "$(backend)" Running
z trusted on
check "turning it on again pauses" "$(backend)" Stopped

z trusted off
z up
on_wifi Cafe
z trusted home exit
z trusted on
echo on > "$work/exit"
on_wifi Lab39
z trusted check
check "home exit: the exit node goes off at home" "$(cat "$work/exit")" off
check "home exit: the network stays on" "$(backend)" Running
on_wifi Cafe
z trusted check
check "home exit: the exit node comes back elsewhere" "$(cat "$work/exit")" on
on_wifi Lab39
z trusted check
echo on > "$work/exit"
z trusted check
check "home exit: an exit chosen at home goes off there too" "$(cat "$work/exit")" off
z down
check "home exit: the switch is not about the exit node" "$(state)" "paused=Home "
z up
z trusted off
check "home exit: Pause At Home off brings it back at home" "$(cat "$work/exit")" on
z trusted on
echo > "$work/prior"
on_wifi Cafe
z trusted check
check "home exit: None chosen at home stays None" "$(cat "$work/exit") $(state)" "off paused= "
echo n1 > "$work/prior"
echo on > "$work/exit"
on_wifi Lab39
z trusted check
z trusted home pause
check "changing to pause at home brings the exit back and pauses it all" \
  "$(cat "$work/exit") $(backend) $(state)" "on Stopped paused=Home "
z trusted home exit
check "and back turns only the exit off" "$(cat "$work/exit") $(backend)" "off Running"

on_wifi Cafe
z trusted check
z trusted home pause
z trusted remove Home
on_wifi Lab39
z trusted add Home --any-ssid --check 10.9.0.1:18443 > /dev/null
check "a network without a Wi-Fi name pauses too" "$(backend)" Stopped

names() { cut -f 1 "$work/state/trusted-networks" | tr '\n' ' '; }
z trusted add 'Lab\t:1' --check 10.9.0.1:18443 > /dev/null
z trusted add 'Lab\t:1' --check 10.9.0.1:18443 > /dev/null
z trusted add 10 --check 10.9.0.1:18443 > /dev/null
z trusted add 1e1 --check 10.9.0.1:18443 > /dev/null
check "names are compared letter by letter" "$(names)" 'Home Lab\t:1 10 1e1 '
for name in 'Lab\t:1' 10 1e1; do z trusted remove "$name"; done
check "and removed the same way" "$(names)" "Home "
if z trusted add $'Lab\nHome' --check 10.9.0.1:18443 > /dev/null 2>&1; then
  check "a name with a line break is refused" accepted refused
else
  check "a name with a line break is refused" refused refused
fi

if z trusted add Other --check 10.9.0.1:18999 > /dev/null 2>&1; then
  check "a router check that does not answer is refused" accepted refused
else
  check "a router check that does not answer is refused" refused refused
fi

check "trusted here names the network and the router" \
  "$(z trusted here | head -c 6)" "$(printf 'Lab39\t')"
z down
z up > /dev/null
z trusted off
check "Activity gets the changes in order" \
  "$(tail -n 4 "$work/state/changes" | cut -f 2 | tr '\n' ' ')" "off on paused resumed "
check "a change of the setting names no network" "$(tail -n 1 "$work/state/changes" | cut -f 3)" ""
check "a pause names its network" "$(grep -c "$(printf 'paused\tHome')" "$work/state/changes" | sed 's/^[1-9].*/some/')" some

[[ $fails -eq 0 ]] || { echo "$fails failed" >&2; exit 1; }
echo "all passed"
