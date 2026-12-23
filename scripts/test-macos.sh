#!/usr/bin/env bash
# Checks the macOS app with real connections (docs/macos.md):
#
# - the disk image holds one app that runs on this Mac's processor, with a whole signature;
# - it works as the member, refuses root and has no firewall;
# - with tailscaled and a Headscale server on this Mac: joining, the on/off switch, pausing on a
#   trusted network, connecting there with Pause At Home off, and a backup that comes back;
# - the open app pauses and resumes the network by itself, and nothing of it runs after its end;
# - it finds the app from Tailscale's site, played by a stand-in, by its port and token files.
#
#   scripts/test-macos.sh <ZTNET.dmg> <folder with headscale and tailscaled> [folder for screenshots]
#
# Changes the computer: run it on a throwaway Mac, as an administrator with sudo and signed in at
# the screen. Needs openssl and python3.
set -euo pipefail

dmg=${1-}
programs=${2-}
screens=${3-}
[[ -f "$dmg" && -x "$programs/headscale" && -x "$programs/tailscaled" ]] || {
  echo "Usage: $0 <ZTNET.dmg> <folder with headscale and tailscaled> [folder for screenshots]" >&2
  exit 2
}
if [[ -e /Library/Tailscale || -e /var/run/tailscaled.socket ]]; then
  echo "This Mac already has Tailscale." >&2
  exit 2
fi

app=/Applications/ZTNET.app
ztnet=$app/Contents/MacOS/ztnet
work=$(mktemp -d)
pids=()
failed=()
cleanup() {
  pkill -f "$app/Contents/MacOS" || true
  sudo pkill -f "$programs/tailscaled" || true
  for pid in "${pids[@]:-}"; do [[ -z "$pid" ]] || kill "$pid" 2> /dev/null || true; done
  sudo rm -rf /Library/Tailscale
  sudo ifconfig lo0 -alias 192.0.2.10 2> /dev/null || true
  for log in "$HOME/Library/Logs/ZTNET.log" "$work/headscale.log" "$work/tailscaled.log"; do
    [[ ! -f "$log" ]] || { echo "== $log" && tail -n 40 "$log"; }
  done
}
trap cleanup EXIT

ok() { echo "ok: $*"; }
# Goes on after a failure, so one run tells about all of them.
fail() {
  echo "FAILED: $*"
  failed+=("$*")
}
# check <what> <command>...
check() {
  local what=$1
  shift
  if "$@" > /dev/null 2>&1; then ok "$what"; else fail "$what"; fi
}
# until_true <what> <command>...: waits up to 30 seconds.
until_true() {
  local what=$1
  shift
  for _ in $(seq 60); do
    if "$@" > /dev/null 2>&1; then
      ok "$what"
      return
    fi
    sleep 0.5
  done
  fail "$what"
}
run() { "$ztnet" "$@" || fail "ztnet $*"; }
refused() {
  local what=$1 out
  shift
  if out=$("$@" 2>&1); then fail "$what is not refused"; else ok "$what is refused ($out)"; fi
}
# One request of the window about the network, as JSON, and one value of the answer.
ask() {
  python3 -I - "$ztnet" "$1" "${2-}" << 'PYTHON'
import json, subprocess, sys

program, request, path = sys.argv[1:]
done = subprocess.run([program, "desktop"], input=request + "\n", capture_output=True, text=True, timeout=60)
answer = json.loads(done.stdout.splitlines()[0])
if not answer["ok"]:
    sys.exit(f"{request}: {answer['error']}")
value = answer["result"]
for key in filter(None, path.split(".")):
    value = value[int(key) if key.isdigit() else key]
print(value if isinstance(value, str) else json.dumps(value))
PYTHON
}
is() { [[ "$(ask '{"op":"state"}' "$1")" == "$2" ]]; }
network_is() { is network.state "$1"; }

mkdir "$work/image"
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$work/image" "$dmg"
check "the disk image has a link to Applications" test -L "$work/image/Applications"
cp -R "$work/image/ZTNET.app" /Applications/
hdiutil detach -quiet "$work/image"
check "the signature covers the whole app" codesign --verify --deep --strict "$app"
for program in ztnet ztnet-desktop; do
  architectures=$(lipo -archs "$app/Contents/MacOS/$program")
  [[ " $architectures " == *" $(uname -m) "* ]] || fail "$program is for $architectures"
done
codesign -dv "$app" 2>&1 | grep -E 'Identifier|Signature|flags' || true
spctl --assess --verbose "$app" 2>&1 || echo "note: Gatekeeper asks before it opens a downloaded copy"

run help > /dev/null
refused "root" sudo "$ztnet" down
refused "a firewall rule" "$ztnet" firewall block /bin/ls
refused "the network without Tailscale" "$ztnet" up

cat > "$work/headscale.yaml" << YAML
server_url: http://127.0.0.1:8080
listen_addr: 127.0.0.1:8080
metrics_listen_addr: 127.0.0.1:9090
grpc_listen_addr: 127.0.0.1:50443
noise:
  private_key_path: $work/noise_private.key
prefixes:
  v4: 100.64.0.0/10
  v6: fd7a:115c:a1e0::/48
  allocation: sequential
derp:
  server:
    enabled: true
    region_id: 999
    region_code: hub
    region_name: Hub
    stun_listen_addr: 127.0.0.1:3478
    private_key_path: $work/derp_server_private.key
    automatically_add_embedded_derp_region: true
    ipv4: 127.0.0.1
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
unix_socket: $work/headscale.sock
disable_check_updates: true
YAML
headscale() { "$programs/headscale" -c "$work/headscale.yaml" "$@"; }
"$programs/headscale" -c "$work/headscale.yaml" serve > "$work/headscale.log" 2>&1 &
pids+=($!)
until_true "the server runs" curl -fsS http://127.0.0.1:8080/health
headscale users create sam > /dev/null
key=$(headscale preauthkeys create --user 1 -o json | python3 -Ic 'import json, sys; print(json.load(sys.stdin)["key"])')
sudo mkdir "$work/tailscale"
# shellcheck disable=SC2024 # The log is ours, not root's.
sudo "$programs/tailscaled" --statedir="$work/tailscale" > "$work/tailscaled.log" 2>&1 &

until_true "tailscaled answers" network_is NeedsLogin
ask "{\"op\":\"join\",\"server\":\"http://127.0.0.1:8080\",\"token\":\"$key\",\"device\":\"mac\"}" > /dev/null ||
  fail "join"
until_true "the device joins with a token" network_is Running
ask '{"op":"state"}'
check "it has the chosen name" is network.device mac
run down
until_true "the switch disconnects" network_is Stopped
run up
until_true "the switch connects" network_is Running

# A stand-in for the router's web page.
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=router \
  -keyout "$work/router.key" -out "$work/router.crt" 2> /dev/null
pin="sha256//$(openssl x509 -in "$work/router.crt" -pubkey -noout | openssl pkey -pubin -outform der |
  openssl dgst -sha256 -binary | openssl base64)"
router() {
  openssl s_server -accept 8443 -key "$work/router.key" -cert "$work/router.crt" -www \
    < /dev/null > /dev/null 2>&1 &
  router=$!
  pids+=("$router")
  sleep 1
}
router
run trusted add Home --check 127.0.0.1:8443
run trusted list
until_true "it pauses on a trusted network" network_is Stopped
check "it says where it paused" is trusted.paused Home
check "the pin is the one openssl computes" is trusted.networks.0.pin "$pin"
run up
check "the switch on at home stays paused" is trusted.paused Home
run trusted off
until_true "Pause At Home off connects at home" network_is Running
run down
run trusted on
run trusted off
sleep 3
check "the setting does not turn on what the switch turned off" network_is Stopped
run up
until_true "the switch connects at home with the setting off" network_is Running
run trusted on
until_true "Pause At Home on pauses again" network_is Stopped
run backup "$work/backup.json"
check "only the member reads the backup" test "$(stat -f %Lp "$work/backup.json")" = 600
run trusted remove Home
check "the network is forgotten" is trusted.networks '[]'
run restore --yes "$work/backup.json"
check "the backup brings it back" is trusted.networks.0.name Home
run trusted remove Home
until_true "it runs when no network is trusted" network_is Running

watching() { pgrep -f "$ztnet watch"; }
not_watching() { ! watching; }
window_open() { pgrep -f "$app/Contents/MacOS/ztnet-desktop"; }
open "$app"
until_true "the app opens" window_open
until_true "and follows the networks" watching
run trusted add Home --check 127.0.0.1:8443
until_true "it pauses again" network_is Stopped
# The app notices by itself that the network is another one: another router answers.
kill "$router"
sudo ifconfig lo0 alias 192.0.2.10 255.255.255.255
until_true "the open app resumes by itself on another network" network_is Running
router
sudo ifconfig lo0 -alias 192.0.2.10
until_true "the open app pauses by itself back at home" network_is Stopped
check "the app keeps running" window_open
if [[ -n "$screens" ]]; then
  mkdir -p "$screens"
  sleep 5
  screencapture -x "$screens/desktop.png" || echo "note: no screenshot"
fi
# As in a crash: the app has no chance to end its command.
pkill -KILL -f "$app/Contents/MacOS/ztnet-desktop"
until_true "nothing of the app runs after its end" not_watching
run trusted remove Home
until_true "it resumes when the network is no longer trusted" network_is Running

# The app from Tailscale's site listens on a port and leaves the port and a token in files.
cat > "$work/site-app.py" << 'PYTHON'
import base64, socket, socketserver, sys

wanted = b"Authorization: Basic " + base64.b64encode(b":s3cret") + b"\r\n"


class Door(socketserver.StreamRequestHandler):
    def handle(self):
        head = b""
        while not head.endswith(b"\r\n\r\n"):
            line = self.rfile.readline()
            if not line:
                return
            head += line
        if wanted not in head:
            self.wfile.write(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            return
        length = next((int(line.split(b":")[1]) for line in head.lower().split(b"\r\n")
                       if line.startswith(b"content-length:")), 0)
        inside = socket.socket(socket.AF_UNIX)
        inside.connect("/var/run/tailscaled.socket")
        inside.sendall(head.replace(wanted, b"Connection: close\r\n", 1) + self.rfile.read(length))
        while data := inside.recv(65536):
            self.wfile.write(data)
        with open(sys.argv[1], "a") as log:
            log.write(head.split(b"\r\n")[0].decode() + "\n")


socketserver.ThreadingTCPServer(("127.0.0.1", 41112), Door).serve_forever()
PYTHON
python3 -I "$work/site-app.py" "$work/site-app.log" &
pids+=($!)
until_true "the stand-in runs" nc -z 127.0.0.1 41112
# tailscaled made this folder for root alone; the app's is open to everyone.
sudo chmod 755 /Library/Tailscale
sudo ln -s 41112 /Library/Tailscale/ipnport
sudo sh -c 'umask 077 && printf s3cret > /Library/Tailscale/sameuserproof-41112'
sudo chown "root:admin" /Library/Tailscale/sameuserproof-41112
sudo chmod 640 /Library/Tailscale/sameuserproof-41112
run down
until_true "the switch works through the site's app" network_is Stopped
check "with its port and token" grep -q '^PATCH ' "$work/site-app.log"
sudo rm -rf /Library/Tailscale

ask '{"op":"sign_out"}' > /dev/null || fail "sign out"
until_true "the device signs out" network_is NeedsLogin

if ((${#failed[@]})); then
  printf '%d checks failed:\n' "${#failed[@]}"
  printf '  %s\n' "${failed[@]}"
  exit 1
fi
echo "All checks passed."
