#!/usr/bin/env bash
# Bring apps/apk/ up to a newer upstream Tailscale Android release as one
# linear commit, keeping our own changes on top.
#
# Usage:
#   scripts/sync-upstream.sh                      # newest stable release-branch/X.Y upstream
#   scripts/sync-upstream.sh release-branch/1.108 # a specific branch or tag
#
# scripts/upstream.env records the upstream commit apps/apk/ is based on. The
# script fetches that commit and the new one (depth 1 each), takes the upstream
# diff between them and applies it under apps/apk/ with a three-way merge, so our
# changes survive and any overlap shows up as ordinary conflict markers. The
# result is a normal commit, so the pull request can be rebase merged.
#
# Exit status: 0 when apps/apk/ was synced or already matches upstream, 2 when
# the upstream diff conflicts with our changes (scripts/upstream.env is updated
# and staged, the conflicts are left for a person), 1 for any other failure.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

STATE="scripts/upstream.env"
PREFIX="apps/apk"

if [[ -n "$(git status --porcelain)" ]]; then
  echo "Working tree is not clean. Commit or stash first." >&2
  exit 1
fi

UPSTREAM_URL="$(sed -n 's/^UPSTREAM_URL=//p' "$STATE")"
BASE="$(sed -n 's/^UPSTREAM_COMMIT=//p' "$STATE")"
if [[ -z "$UPSTREAM_URL" || -z "$BASE" ]]; then
  echo "$STATE must set UPSTREAM_URL and UPSTREAM_COMMIT." >&2
  exit 1
fi

REF="${1:-}"
if [[ -z "$REF" ]]; then
  # Tailscale stable releases have an even minor version; odd minors are
  # unstable builds and never become a sync target by default.
  # Upstream chooses these names, and Git allows shell and sed characters in them: only
  # release-branch/<number>.<number> is taken, filtered before sorting.
  REF="$(git ls-remote --heads "$UPSTREAM_URL" 'release-branch/*' \
    | awk '{print $2}' | sed 's#refs/heads/##' \
    | grep -xE 'release-branch/[0-9]+\.[0-9]+' \
    | awk -F. '$2 % 2 == 0' | sort -V | tail -1 || true)"
fi
if [[ -z "$REF" ]]; then
  echo "No upstream release branch found." >&2
  exit 1
fi

git fetch --quiet --depth=1 "$UPSTREAM_URL" "$BASE"
git fetch --quiet --depth=1 "$UPSTREAM_URL" "$REF"
TARGET="$(git rev-parse FETCH_HEAD)"

if [[ "$TARGET" == "$BASE" ]]; then
  echo "$PREFIX/ already matches upstream $REF ($TARGET)."
  exit 0
fi
echo "Syncing $PREFIX/ from $BASE to $REF ($TARGET)"

applied=0
git diff --binary --full-index "$BASE" "$TARGET" \
  | git apply --3way --index --directory="$PREFIX" || applied=$?

printf 'UPSTREAM_URL=%s\nUPSTREAM_REF=%s\nUPSTREAM_COMMIT=%s\n' "$UPSTREAM_URL" "$REF" "$TARGET" > "$STATE"
git add "$STATE"

VERSION="$(sed -n 's/^[[:space:]]*tailscale\.com v//p' "$PREFIX/go.mod" | head -1)"
MESSAGE="chore(upstream): sync apps/apk with tailscale-android $REF

Upstream commit $TARGET, tailscale.com v$VERSION."

if [[ "$applied" -ne 0 ]]; then
  if [[ -z "$(git ls-files --unmerged)" ]]; then
    echo "git apply failed without leaving conflicts; see the error above." >&2
    exit 1
  fi
  echo
  echo "The upstream diff overlaps our changes. Resolve the conflict markers," >&2
  echo "git add the files, then commit with:" >&2
  echo "  git commit -m \"chore(upstream): sync apps/apk with tailscale-android $REF\"" >&2
  exit 2
fi

git commit --quiet -m "$MESSAGE"
echo
echo "Done. $PREFIX/ is at upstream $REF ($TARGET), tailscale.com v$VERSION."
echo "Next: walk the 'Our custom changes' list in README.md and confirm each one still works."
