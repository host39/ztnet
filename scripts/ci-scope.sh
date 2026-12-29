#!/usr/bin/env bash
# Only skip checks for positively identified paths. Include both sides of renames.
set -eu

classify() (
  case "$1" in
    push|pull_request) ;;
    *) return 1 ;;
  esac
  [[ "$2" =~ ^[0-9a-f]{40}$ ]] || return 1
  git merge-base --is-ancestor "$2" HEAD 2>/dev/null || return 1

  paths=$(mktemp) || return 1
  trap 'rm -f -- "$paths"' EXIT
  git diff --no-renames --name-only -z "$2" HEAD -- > "$paths" || return 1
  [[ -s "$paths" ]] || return 1
  code=false android=false markdown=false
  while IFS= read -r -d '' path; do
    case "$path" in
      # spec/ holds the vectors that the Go tests under apps/apk/ read too.
      apps/apk/*|spec/*|scripts/android-emulator.sh|scripts/test-android-firewall.sh|scripts/test-android-firewall-probes.sh)
        code=true android=true ;;
      *.md) markdown=true ;;
      apps/*|packages/*|hooks/*|docs/brand/*|Cargo.lock|Cargo.toml|rust-toolchain.toml|rustfmt.toml|\
      scripts/delete-merged-branch|scripts/lint-*|scripts/linux-deb.sh|scripts/macos-dmg.sh|scripts/openwrt-*|scripts/open-sync-pr.sh|scripts/sync-upstream.sh|\
      scripts/test-backup*|scripts/test-desktop*|scripts/test-exit-proton*|scripts/test-firewall*|scripts/test-linux-*|\
      scripts/test-macos.sh|scripts/test-openwrt*|scripts/test-policy.sh|scripts/test-sync-upstream.sh|scripts/test-trusted.sh|scripts/*.ps1)
        code=true ;;
      *) return 1 ;;
    esac
  done < "$paths"
  printf 'code=%s\nandroid=%s\nmarkdown=%s\n' "$code" "$android" "$markdown"
)

classify "${1-}" "${2-}" || printf 'code=true\nandroid=true\nmarkdown=true\n'
