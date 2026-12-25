#!/usr/bin/env bash
# Tests scripts/sync-upstream.sh against a throwaway upstream and fork in a
# temporary directory: a clean sync that skips odd (unstable) minors, a run that
# is already up to date, a conflict with our changes (exit 2), and a dirty tree.
set -euo pipefail

SCRIPT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/sync-upstream.sh"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@example.invalid
export GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@example.invalid
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }

# Upstream: one release branch per version, each a commit on top of the last.
UP="$WORK/upstream"
git init --quiet -b main "$UP"
git -C "$UP" config uploadpack.allowAnySHA1InWant true
release() { # release <minor> <app line> <config line>
  printf 'module example\n\nrequire tailscale.com v1.%s.0\n' "$1" > "$UP/go.mod"
  printf '%s\n' "$2" > "$UP/app.txt"
  printf 'first\n%s\nlast\n' "$3" > "$UP/config.txt"
  git -C "$UP" add -A
  git -C "$UP" commit --quiet -m "1.$1"
  git -C "$UP" branch "release-branch/1.$1"
}
release 2 "app 1.2" "upstream setting"
BASE="$(git -C "$UP" rev-parse HEAD)"
release 4 "app 1.4" "upstream setting"
release 5 "app 1.5 unstable" "upstream setting"

# Fork: apps/apk/ holds upstream 1.2 plus our change to config.txt.
FORK="$WORK/fork"
git init --quiet -b main "$FORK"
mkdir -p "$FORK/apps/apk" "$FORK/scripts"
git -C "$UP" archive "$BASE" | tar -x -C "$FORK/apps/apk"
cp "$SCRIPT" "$FORK/scripts/sync-upstream.sh"
printf 'UPSTREAM_URL=file://%s\nUPSTREAM_REF=release-branch/1.2\nUPSTREAM_COMMIT=%s\n' "$UP" "$BASE" \
  > "$FORK/scripts/upstream.env"
sed -i 's/upstream setting/our setting/' "$FORK/apps/apk/config.txt"
git -C "$FORK" add -A
git -C "$FORK" commit --quiet -m "fork"

run() { (cd "$FORK" && bash scripts/sync-upstream.sh >"$WORK/out" 2>&1) && status=0 || status=$?; }
env_ref() { sed -n 's/^UPSTREAM_REF=//p' "$FORK/scripts/upstream.env"; }

# Upstream can name a branch anything Git allows. This one would run a command inside a sed
# program and sorts after the honest release.
# shellcheck disable=SC2016  # the branch name holds the text, unexpanded
git -C "$UP" branch 'release-branch/9#;1e${IFS}touch${IFS}pwned;true' release-branch/1.4

# 1. Clean sync to the newest even minor, keeping our change.
run
[[ "$status" -eq 0 ]] || { cat "$WORK/out"; fail "clean sync exited $status"; }
[[ "$(env_ref)" == "release-branch/1.4" ]] || fail "synced to $(env_ref), want release-branch/1.4"
grep -qx "app 1.4" "$FORK/apps/apk/app.txt" || fail "upstream change missing"
grep -qx "our setting" "$FORK/apps/apk/config.txt" || fail "our change lost"
[[ -z "$(git -C "$FORK" status --porcelain)" ]] || fail "tree not clean after sync"
grep -q "release-branch/1.4" <<< "$(git -C "$FORK" log -1 --format=%s)" || fail "commit subject"
[[ ! -e "$FORK/pwned" ]] || fail "a branch name ran as code"
pass "clean sync skips the odd minor and odd names, and keeps our change"

# 2. Already up to date: no new commit.
HEAD_BEFORE="$(git -C "$FORK" rev-parse HEAD)"
run
[[ "$status" -eq 0 ]] || fail "up-to-date run exited $status"
[[ "$(git -C "$FORK" rev-parse HEAD)" == "$HEAD_BEFORE" ]] || fail "up-to-date run committed"
grep -q "already matches" "$WORK/out" || fail "up-to-date message"
pass "up-to-date run does nothing"

# 3. Upstream changes the line we changed: conflict, exit 2, nothing committed.
release 6 "app 1.6" "new upstream setting"
run
[[ "$status" -eq 2 ]] || { cat "$WORK/out"; fail "conflict exited $status, want 2"; }
[[ "$(git -C "$FORK" rev-parse HEAD)" == "$HEAD_BEFORE" ]] || fail "conflict committed"
grep -q "apps/apk/config.txt" <<< "$(git -C "$FORK" ls-files --unmerged)" || fail "conflict not left unmerged"
grep -q '^<<<<<<<' "$FORK/apps/apk/config.txt" || fail "no conflict markers"
[[ "$(env_ref)" == "release-branch/1.6" ]] || fail "upstream.env not updated on conflict"
pass "conflict exits 2 and leaves markers"

# 4. A dirty tree is refused.
git -C "$FORK" reset --quiet --hard
echo dirty > "$FORK/apps/apk/app.txt"
run
[[ "$status" -eq 1 ]] || fail "dirty tree exited $status, want 1"
pass "dirty tree is refused"
