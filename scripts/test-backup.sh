#!/usr/bin/env bash
# Checks backup and restore with local stand-ins for both service sockets in a mount namespace:
#
# - a backup restored after a wipe brings back the same configuration;
# - the file is new, private and holds no key;
# - a damaged file, an unknown version and another platform's file change nothing;
# - a restore that fails halfway brings the previous configuration back;
# - what this network does not have is named and skipped;
# - the desktop app's connection saves, previews and restores the same file;
# - nothing is replaced without a yes, or while the change would touch what is paused.
#
#   sudo scripts/test-backup.sh <ztnet-firewalld> [palladium-firewalld]
#
# Needs root, unshare, mount, jq and Python 3.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
helper=${1-}
daemon=${2-}
[[ -x "$helper" && $EUID -eq 0 && ( -z $daemon || -x $daemon ) ]] || {
  echo "Usage: sudo $0 <ztnet-firewalld> [palladium-firewalld]" >&2
  exit 2
}
helper=$(realpath "$helper")
if [[ -n $daemon ]]; then daemon=$(realpath "$daemon"); fi
if [[ ${ZTNET_TEST_BACKUP_PRIVATE-} != 1 ]]; then
  ZTNET_TEST_BACKUP_PRIVATE=1 exec unshare --mount --propagation private bash "$0" "$helper" "$daemon"
fi
mount -t tmpfs tmpfs /run
mkdir -p /run/palladium
work=$(mktemp -d)
firewall=/run/palladium/firewall.sock
export ZTNET_TAILSCALED_SOCKET=$work/tailscaled.sock
export ZTNET_STATE_DIR=$work/state
pids=()

cleanup() {
  for pid in "${pids[@]}"; do kill "$pid" 2> /dev/null || true; done
  rm -rf -- "$work"
}
trap cleanup EXIT
die() {
  echo "FAILED: $*" >&2
  sed 's/^/palladium: /' "$work/palladium.log" >&2
  exit 1
}
same() {
  [[ "$2" == "$3" ]] || die "$1: got [$2], want [$3]"
  echo "ok: $1"
}
holds() {
  [[ "$2" == *"$3"* ]] || die "$1: [$2] does not hold [$3]"
  echo "ok: $1"
}

python3 -I "$ROOT/scripts/test-backup-palladium.py" "$firewall" "$work/firewall.json" > "$work/palladium.log" 2>&1 &
palladium=$!
pids+=("$palladium")
python3 -I "$ROOT/scripts/test-backup-tailscaled.py" "$ZTNET_TAILSCALED_SOCKET" "$work/tailscaled.json" &
pids+=($!)

# A device: its preferences on top of the defaults, and its connection state.
device() {
  jq -n --argjson prefs "$1" --arg state "$2" '{
    prefs: ({ ControlURL: "", ExitNodeID: "", ExitNodeIP: "", AutoExitNode: "",
      InternalExitNodePrior: "", ExitNodeAllowLANAccess: false, CorpDNS: true, RouteAll: false,
      Config: { PrivateNodeKey: "privkey:secret" } } + $prefs),
    status: { BackendState: $state, Peer: {
      a: { ID: "n1", DNSName: "nas.tailnet.example." },
      b: { ID: "n2", DNSName: "exit.tailnet.example.", ExitNodeOption: true } } } }' \
    > "$work/tailscaled.json"
}
rules() {
  jq -cS . "$work/firewall.json"
}
# Everything a backup covers, as the parts store it.
everything() {
  rules
  cat "$work/state/trusted-networks" 2> /dev/null || true
  find "$work/state" \( -name trusted-off -o -name trusted-exit-only \) -printf '%f\n' | sort
  jq -cS '.prefs | del(.InternalExitNodePrior)' "$work/tailscaled.json"
}
# Runs a restore that must fail, prints what it says, and checks that nothing changed.
refused() {
  local before out
  before=$(everything)
  if out=$("$helper" restore "$@" 2>&1); then die "restore $* was accepted"; fi
  [[ "$(everything)" == "$before" ]] || die "restore $* changed the configuration: $out"
  echo "$out"
}

headscale='{"ControlURL":"https://headscale.example.lan","ExitNodeID":"n2","ExitNodeAllowLANAccess":true,"RouteAll":true}'
device "$headscale" Running
mkdir -p "$work/state"
for _ in $(seq 50); do
  if [[ -S "$firewall" && -S "$ZTNET_TAILSCALED_SOCKET" ]]; then break; fi
  sleep 0.1
done

# The rules come in through a restore too: a hand-written file is as good as a saved one.
jq '.valid + { platform: "linux" }' "$ROOT/spec/backup/vectors.json" > "$work/written"
"$helper" restore --yes "$work/written" > "$work/out" || die "the shared example is refused"
same "the rules arrive at the helper" "$(rules | jq '.apps | length')" 3
same "the trusted networks arrive" "$(cut -f 1 "$work/state/trusted-networks" | tr '\n' ' ')" "Home Wired "
same "Exit Node Off arrives" "$(find "$work/state" -name trusted-exit-only | wc -l)" 1

saved=$(everything)
"$helper" backup "$work/backup" > /dev/null
same "the file is private" "$(stat -c %a "$work/backup")" 600
if grep -qi 'privkey\|secret' "$work/backup"; then die "the backup holds a key"; fi
echo "ok: the file holds no key"
if "$helper" backup "$work/backup" 2> /dev/null; then die "an existing file was overwritten"; fi
echo "ok: an existing file is kept"
same "standard output gives the same" "$("$helper" backup - | jq -cS 'del(.created)')" \
  "$(jq -cS 'del(.created)' "$work/backup")"
holds "a matching device says so" "$("$helper" restore "$work/backup")" "already matches"

# A reinstall, signed in to the same network again.
wipe() {
  jq '.valid + { platform: "linux", firewall: { apps: [] },
    trusted: { enabled: true, home: "pause", networks: [] } }' "$ROOT/spec/backup/vectors.json" \
    > "$work/empty"
  "$helper" restore --yes "$work/empty" > /dev/null
  rm -f -- "$work/state/"*
  device '{"ControlURL":"https://headscale.example.lan"}' Running
}
wipe
same "the wiped device has no rules" "$(rules)" '{"apps":[]}'
holds "without a terminal it needs --yes" "$(refused "$work/backup")" "--yes"
out=$("$helper" restore --yes "$work/backup")
holds "the changes are shown" "$out" "Exit node: none -> exit.tailnet.example"
same "a restore after a wipe brings everything back" "$(everything)" "$saved"
wipe
"$helper" restore --yes - < "$work/backup" > /dev/null
same "from standard input too" "$(everything)" "$saved"

# desktop <operation> [backup file]: one request of the desktop app.
desktop() {
  jq -nc --arg op "$1" --rawfile backup "${2:-/dev/null}" \
    '{op: $op} + (if $backup == "" then {} else {backup: $backup} end)' |
    "$helper" desktop | jq -c 'if .ok then .result else .error end'
}
same "the desktop app saves the same" "$(desktop backup | jq -r 'if type == "string" then . else tojson end' | jq -cS 'del(.created)')" \
  "$(jq -cS 'del(.created)' "$work/backup")"
wipe
before=$(everything)
holds "the desktop app shows the changes" "$(desktop preview "$work/backup")" "exit.tailnet.example"
same "a preview changes nothing" "$(everything)" "$before"
desktop restore "$work/backup" > /dev/null
same "the desktop app restores everything" "$(everything)" "$saved"

wipe
"$helper" restore --yes "$work/written" > /dev/null
head -c 400 "$work/backup" > "$work/damaged"
holds "a damaged file is refused" "$(refused --yes "$work/damaged")" "cannot be restored"
jq '.version = 2' "$work/backup" > "$work/newer"
holds "an unknown version is refused" "$(refused --yes "$work/newer")" "unknown format version 2"
jq '.platform = "android"' "$work/backup" > "$work/android"
holds "another platform's file is refused" "$(refused --yes "$work/android")" "made on"
jq '.firewall.apps[0].sites = ["not a site"]' "$work/backup" > "$work/bad-rule"
holds "a file with one bad rule is refused" "$(refused --yes "$work/bad-rule")" "neither a domain"

jq 'del(.firewall) | .network.accept_dns = false' "$work/backup" > "$work/without-firewall"
before_rules=$(rules)
"$helper" restore --yes "$work/without-firewall" > /dev/null
same "an omitted firewall leaves existing rules alone" "$(rules)" "$before_rules"
same "the other settings are restored" "$(jq -r '.prefs.CorpDNS' "$work/tailscaled.json")" false

# The live service must supply an explicit list. Otherwise a faulty reply could become a
# backup that clears the rules when restored.
cp "$work/firewall.json" "$work/saved-firewall.json"
jq 'del(.apps)' "$work/saved-firewall.json" > "$work/firewall.json"
if out=$("$helper" backup "$work/bad-export" 2>&1); then die "malformed rules were backed up"; fi
holds "a malformed rules reply cannot become a backup" "$out" "no list of firewall rules"
[[ ! -e "$work/bad-export" ]] || die "the malformed rules left a backup file"
holds "a malformed rules reply also prevents restore" "$(refused --yes "$work/backup")" \
  "no list of firewall rules"
mv "$work/saved-firewall.json" "$work/firewall.json"

# A versioned service can export legacy policy without dropping newer fields.
before_rules=$(rules)
jq '{version: 2, policy: ., containers: []}' "$work/firewall.json" > "$work/export.json"
"$helper" backup "$work/legacy-projection" > /dev/null
same "the rules export preserves a legacy policy" "$(jq -cS '.firewall' "$work/legacy-projection")" \
  "$before_rules"
holds "versioned restore waits for session-bound validation and confirmation" \
  "$(refused --yes "$work/backup")" "requires a versioned confirmation session"
jq '.firewall.apps = []' "$work/backup" > "$work/preview-restore"
jq '.firewall' "$work/preview-restore" > "$work/preview-expected.json"
before=$(everything)
ln -s "$helper" "$work/device"
sed "s|^DEVICE=.*|DEVICE=$work/device|" "$ROOT/apps/linux/ztnet" > "$work/ztnet"
out=$(ZTNET_LOCK="$work/nonexistent/lock" bash "$work/ztnet" restore --preview "$work/preview-restore")
holds "versioned preview through ztnet lists what would be removed" "$out" " -> no rule"
same "versioned preview leaves policy and network settings alone" "$(everything)" "$before"
cp "$work/preview-restore" "$work/--preview"
for invalid in '--preview' '--yes --preview' '--preview --yes'; do
  read -ra args <<< "$invalid"
  if out=$(cd "$work" && "$helper" restore "${args[@]}" 2>&1); then die "invalid preview syntax was accepted"; fi
  holds "invalid preview syntax is refused" "$out" "Usage: ztnet restore --preview"
done
same "invalid preview syntax leaves configuration alone" "$(everything)" "$before"
printf '%s\n' '{"ok":false,"error":{"code":"stale_revision","message":"Policy changed"}}' > "$work/preview-response.json"
holds "versioned preview reports stale rules without trying to apply" \
  "$(refused --preview "$work/preview-restore")" "stale_revision"
printf '%s\n' '{"ok":false,"error":{"code":"permission_denied","message":"Grant was revoked"}}' > "$work/preview-response.json"
holds "versioned preview reports revoked grants" \
  "$(refused --preview "$work/preview-restore")" "permission_denied"
printf '%s\n' '{"ok":true,"result":{"can_activate":false}}' > "$work/preview-response.json"
holds "versioned preview requires a positive validation" \
  "$(refused --preview "$work/preview-restore")" "did not validate"
printf '%s\n' '{"ok":true,"result":{"can_activate":true,"error":"contradiction"}}' > "$work/preview-response.json"
holds "versioned preview refuses a contradictory validation result" \
  "$(refused --preview "$work/preview-restore")" "invalid restore preview data"
printf '%s\n' '{"ok":true,"result":{"can_activate":true},"error":{"code":"permission_denied","message":"Denied"}}' > "$work/preview-response.json"
holds "versioned preview refuses a mixed success and error reply" \
  "$(refused --preview "$work/preview-restore")" "invalid restore preview reply"
rm "$work/preview-response.json"
printf '["policy.read","destinations.read"]' > "$work/grants.json"
holds "versioned preview requires policy management permission" \
  "$(refused --preview "$work/preview-restore")" "did not authorize restore preview"
rm "$work/grants.json"
jq '.firewall.apps = [{app: "org.example.New", mode: "limit", sites: ["192.0.2.0/24", "fd00::/8"]}]' \
  "$work/backup" > "$work/preview-with-rule"
jq '.firewall' "$work/preview-with-rule" > "$work/preview-expected.json"
holds "versioned preview validates the exact proposed application rule" \
  "$("$helper" restore --preview "$work/preview-with-rule")" "org.example.New: no rule ->"
same "preview with an added rule changes nothing" "$(everything)" "$before"
for policy in '.policy.version = 2' '.containers = [{"id":"container:example","rule":{"mode":"block"}}]'; do
  jq "{version: 2, policy: ., containers: []} | $policy" "$work/firewall.json" > "$work/export.json"
  if out=$("$helper" backup "$work/lossy-export" 2>&1); then die "a lossy backup was accepted"; fi
  holds "the newer policy cannot become a legacy backup" "$out" "cannot preserve the current Palladium policy"
  [[ ! -e "$work/lossy-export" ]] || die "the incomplete backup was written"
  holds "the newer live policy cannot be replaced from a legacy backup" \
    "$(refused --yes "$work/backup")" "cannot preserve the current Palladium policy"
done
jq '.network.accept_dns = true' "$work/without-firewall" > "$work/restore-network"
"$helper" restore --yes "$work/restore-network" > /dev/null
same "the newer policy does not stop a network-only restore" "$(jq -r '.prefs.CorpDNS' "$work/tailscaled.json")" true
same "the network-only restore does not change policy" "$(rules)" "$before_rules"
jq '{version: 2, policy: {}, containers: []}' "$work/firewall.json" > "$work/export.json"
holds "a versioned export still requires an explicit app list" "$(refused --yes "$work/backup")" "invalid rules export data"
printf '["policy.read"]' > "$work/grants.json"
holds "an export operation does not substitute for a destination-read grant" \
  "$(refused --yes "$work/backup")" "did not authorize rules export"
rm "$work/export.json" "$work/grants.json"

wipe
touch "$work/tailscaled.json.refuse"
holds "a restore that fails halfway is undone" "$(refused --yes "$work/backup")" \
  "the previous configuration is back"
rm -- "$work/tailscaled.json.refuse"

device '{}' Running
out=$("$helper" restore --yes "$work/backup")
holds "another control server is named and skipped" "$out" "Skipped: the control server"
same "and kept" "$(jq -r .prefs.ControlURL "$work/tailscaled.json")" ""
device '{}' NeedsLogin
"$helper" restore --yes "$work/backup" > /dev/null
same "before the sign-in the control server is restored" \
  "$(jq -r .prefs.ControlURL "$work/tailscaled.json")" "https://headscale.example.lan"
device "$headscale" Running
jq '.network.exit_node = "gone.tailnet.example"' "$work/backup" > "$work/gone"
holds "a missing exit node is named and skipped" "$("$helper" restore --yes "$work/gone")" \
  "Skipped: the exit node gone.tailnet.example"

printf 'paused=Home\n' > "$work/state/trusted-state"
device '{"ControlURL":"https://headscale.example.lan","InternalExitNodePrior":"n2","ExitNodeAllowLANAccess":true,"RouteAll":true}' Running
same "the exit node paused at home is in the backup" \
  "$("$helper" backup - | jq -r .network.exit_node)" exit.tailnet.example
holds "the mode does not change while paused" "$(refused --yes "$work/empty")" "paused right now"

# Exercise the same accepted UNIX socket that systemd passes to the root helper.
# Use a private bind-mounted group file so the fixture never edits host accounts.
getent group | grep -v '^palladium:' > "$work/group"
mount --bind "$work/group" /etc/group
printf '#!/bin/sh\nexit 0\n' > "$work/network-command"
chmod 755 "$work/network-command"
before_rules=$(rules)
ZTNET_COMMAND="$work/network-command" python3 -I "$ROOT/scripts/test-backup-peer.py" "$helper" /run/ztnet-peer.sock deny
echo "ok: a non-member's desktop backup omits Palladium"
same "a non-member's desktop restore leaves Palladium alone" "$(rules)" "$before_rules"
ZTNET_COMMAND="$work/network-command" python3 -I "$ROOT/scripts/test-backup-peer.py" "$helper" /run/ztnet-peer.sock revoked
same "an old session with revoked membership cannot restore Palladium" "$(rules)" "$before_rules"
printf 'palladium:x:4279:nobody\n' >> "$work/group"
ZTNET_COMMAND="$work/network-command" python3 -I "$ROOT/scripts/test-backup-peer.py" "$helper" /run/ztnet-peer.sock pending
same "without the active group a member's restore cannot change Palladium" "$(rules)" "$before_rules"
ZTNET_COMMAND="$work/network-command" python3 -I "$ROOT/scripts/test-backup-peer.py" "$helper" /run/ztnet-peer.sock allow
echo "ok: a Palladium member's desktop backup includes its rules"
umount /etc/group

# The old files still restore the network when Palladium is absent.
kill "$palladium"
wait "$palladium" 2>/dev/null || true
unlink "$firewall"
"$helper" backup "$work/network-only" > /dev/null
same "a network-only backup omits the firewall section" "$(jq 'has("firewall")' "$work/network-only")" false
rm -- "$work/state/trusted-state"
device '{"ControlURL":"https://headscale.example.lan"}' Running
out=$("$helper" restore --yes "$work/backup")
holds "restore skips missing Palladium" "$out" "Firewall rules: Palladium is unavailable to this session."
same "restore still restores the network" "$(jq -r '.prefs.ExitNodeID' "$work/tailscaled.json")" n2

# Exercise the exact merged daemon over the Unix socket. Its network namespace
# isolates nftables and queues. The daemon starts with enforcement off and without
# the optional web service.
if [[ -n $daemon ]]; then
  mkdir "$work/palladium-state"
  jq '.firewall | .apps |= map(del(.networks, .skip_exit)) |
    .apps[0].sites += ["10.0.0.0/8", "fd00::/8"]' "$work/backup" > "$work/live-rules.json"
  jq '{on: false, rules: .}' "$work/live-rules.json" > "$work/palladium-state/rules.json"
  unshare --net "$daemon" daemon --socket "$firewall" --state "$work/palladium-state" \
    --rules "$work/palladium-state/rules.json" --grants "$work/palladium-grants.json" \
    > "$work/palladium.log" 2>&1 &
  daemon_pid=$!
  pids+=("$daemon_pid")
  for _ in $(seq 100); do
    if [[ -S $firewall ]] &&
      PALLADIUM_FIREWALL_SOCKET="$firewall" "$daemon" status >/dev/null 2>&1; then
      break
    fi
    kill -0 "$daemon_pid" 2>/dev/null || die "the live Palladium daemon stopped"
    sleep 0.1
  done
  PALLADIUM_FIREWALL_SOCKET="$firewall" "$daemon" status >/dev/null 2>&1 ||
    die "the live Palladium daemon did not become ready"
  "$helper" backup "$work/live-backup" > /dev/null
  same "live daemon export preserves the saved rules without its web server" \
    "$(jq -cS '.firewall' "$work/live-backup")" "$(jq -cS . "$work/live-rules.json")"
  jq '.firewall.apps = [] | .network.accept_dns = false' "$work/backup" > "$work/live-restore"
  out=$("$helper" restore --preview "$work/live-restore")
  holds "the live daemon validates an application policy preview" "$out" " -> no rule"
  out=$(jq '.firewall.apps = [{app: "org.example.New", mode: "limit", sites: ["192.0.2.0/24", "fd00::/8"]}]' \
    "$work/live-restore" | "$helper" restore --preview -)
  holds "the live daemon validates a nonempty application policy" "$out" "org.example.New: no rule ->"
  same "live preview leaves local DNS alone" "$(jq -r '.prefs.CorpDNS' "$work/tailscaled.json")" true
  same "live preview leaves the daemon policy alone" \
    "$("$helper" backup - | jq -cS '.firewall')" "$(jq -cS . "$work/live-rules.json")"
  if out=$("$helper" restore --yes "$work/live-restore" 2>&1); then die "versioned restore was accepted"; fi
  holds "the live versioned daemon requires the versioned restore path" "$out" "versioned confirmation session"
  same "a refused versioned restore leaves local DNS alone" "$(jq -r '.prefs.CorpDNS' "$work/tailscaled.json")" true
  same "a refused versioned restore leaves the daemon policy alone" \
    "$("$helper" backup - | jq -cS '.firewall')" "$(jq -cS . "$work/live-rules.json")"
  "$helper" restore --yes "$work/without-firewall" > /dev/null
  same "network-only restore changes local DNS" "$(jq -r '.prefs.CorpDNS' "$work/tailscaled.json")" false
  same "network-only restore leaves the live daemon policy alone" \
    "$("$helper" backup - | jq -cS '.firewall')" "$(jq -cS . "$work/live-rules.json")"
fi

echo "all passed"
