#!/usr/bin/env bash
# The pull request step of .github/workflows/upstream-sync.yml (ADR-001). Every run repeats what
# is still missing for the synced commit: the branch, its pull request and the CI run on it. So a
# step that failed once is tried again, and the run stays red until it works.
#
# Reads REF, COMMIT, BRANCH and REPO from the environment. HEAD is the sync commit.
set -euo pipefail

# One branch per upstream commit. A second push would be refused, as each run makes a new commit.
if git ls-remote --exit-code --heads origin "$BRANCH" > /dev/null; then
  git fetch --quiet origin "$BRANCH"
  head=FETCH_HEAD
else
  git push origin "HEAD:refs/heads/$BRANCH"
  head=HEAD
fi

# A pull request in any state counts: one that a person closed stays closed.
url="$(gh pr list --repo "$REPO" --head "$BRANCH" --state all --json url,state \
  --jq '.[0] | select(.) | "\(.state) \(.url)"')"
if [[ -n "$url" ]]; then
  if [[ "$url" != OPEN\ * ]]; then
    echo "$BRANCH has a pull request that is not open: ${url#* }"
    exit 0
  fi
  url="${url#* }"
  echo "$BRANCH already has $url"
else
  body="$(mktemp)"
  draft=()
  {
    echo "Automated sync of \`apps/apk/\` to upstream tailscale-android \`$REF\` (\`$COMMIT\`), opened by the Upstream sync workflow."
    echo
    # The branch may come from an earlier run, so its own commit says whether it holds markers.
    if [[ "$(git log -1 --format=%s "$head")" == *"(conflicts)" ]]; then
      echo "The upstream diff conflicts with our changes. These files hold conflict markers; resolve them on this branch before merging:"
      echo
      while read -r file; do echo "- \`$file\`"; done < <(git grep -lE '^<<<<<<< ' "$head" -- apps/apk | sed 's/^[^:]*://')
      echo
    fi
    echo "Before merging, walk the \"Our Custom Changes\" list in the README and confirm each one still works (docs/dev.md)."
  } > "$body"
  if grep -q 'conflicts with our changes' "$body"; then draft=(--draft); fi
  url="$(gh pr create --repo "$REPO" --base main --head "$BRANCH" "${draft[@]}" \
    --title "chore(upstream): sync apps/apk with tailscale-android $REF" --body-file "$body")"
  rm -f -- "$body"
  echo "Opened $url"
fi

# Pull requests opened with GITHUB_TOKEN start no workflows, so run CI here.
runs="$(gh run list --repo "$REPO" --workflow code-quality.yml --branch "$BRANCH" --json databaseId --jq length)"
if [[ "$runs" == 0 ]]; then
  gh workflow run code-quality.yml --repo "$REPO" --ref "$BRANCH"
fi

# Close older sync pull requests that this one supersedes (closing, not deleting).
gh pr list --repo "$REPO" --state open --json number,headRefName \
  --jq ".[] | select(.headRefName | startswith(\"upstream-sync/\")) | select(.headRefName != \"$BRANCH\") | .number" \
  | while read -r number; do
    gh pr close "$number" --repo "$REPO" --comment "Superseded by $url."
  done
