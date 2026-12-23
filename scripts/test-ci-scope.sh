#!/usr/bin/env bash
set -euo pipefail
script="$(cd "$(dirname "$0")" && pwd)/ci-scope.sh"
fixture=$(mktemp -d)
trap 'rm -rf -- "$fixture"' EXIT
cd "$fixture"
git init -q
git config user.name 'Scope test'
git config user.email 'scope@example.test'
git config commit.gpgsign false

commit() {
  git add -A
  git commit -qm fixture
}
expect() {
  local actual
  actual=$(bash "$script" "$1" "$2" | cut -d= -f2 | paste -sd ' ')
  if [[ "$actual" != "$3" ]]; then
    printf 'Expected code, android and markdown flags %s, got %s\n' "$3" "$actual" >&2
    exit 1
  fi
}

mkdir -p apps/apk apps/mcp docs spec/trusted
touch README.md
commit
base=$(git rev-parse HEAD)
full='true true true'
expect workflow_dispatch "$base" "$full"
expect push invalid "$full"
expect pull_request "$base" "$full"
touch apps/mcp/main.rs
commit
expect pull_request "$base" 'true false false'
git mv apps/mcp/main.rs apps/apk/page.go
commit
expect push HEAD "$full"
expect push "$(git rev-parse HEAD^)" 'true true false'
git rm -q apps/apk/page.go
commit
expect push "$(git rev-parse HEAD^)" 'true true false'
touch spec/trusted/vectors.json
commit
expect push "$(git rev-parse HEAD^)" 'true true false'
touch 'docs/new notes.md'
commit
expect push "$(git rev-parse HEAD^)" 'false false true'
mkdir -p apps/apk
touch apps/apk/README.md
commit
expect push "$(git rev-parse HEAD^)" 'true true false'
touch Cargo.lock
commit
expect push "$(git rev-parse HEAD^)" 'true false false'
mkdir -p packages/windows scripts
touch packages/windows/lib.rs scripts/{test-windows.ps1,macos-dmg.sh,test-macos.sh}
commit
expect push "$(git rev-parse HEAD^)" 'true false false'
touch unknown
commit
expect push "$(git rev-parse HEAD^)" "$full"
