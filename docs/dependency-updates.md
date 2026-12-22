# Dependency Updates

Routine dependency updates wait at least seven full days after the upstream release, so a compromised or broken release is likely pulled before it reaches a lock file. A verified Critical CVE fix skips the wait. The shared procedure is the [DotMCP dependency updates skill](https://github.com/atb00ker/dotmcp/blob/main/development/skills/dependency-updates/SKILL.md).

This page covers the root: the Cargo workspace and GitHub Actions. The Go and Gradle dependencies under `apps/apk/` are upstream's and arrive with the [upstream sync](dev.md#upstream-sync).

## Where the Cooldown Lives

| Tool | Setting | Covers |
| --- | --- | --- |
| Dependabot | `cooldown: default-days: 7` on every ecosystem in [`.github/dependabot.yml`](../.github/dependabot.yml) | Cargo and GitHub Actions |
| Cargo | No setting on stable Cargo | `cargo update` resolves the newest release, so check the merge rule below by hand |

## Merging a Routine Update

1. Find the upstream publication time of each new version, including versions that appear only in a lock file. For a grouped PR, the newest version sets the date. The PR's creation date does not count.
2. Keep the PR open until that version is seven full days old. Note the next eligible date on the PR when it is known.
3. Read the release notes and the manifest and lock file diff. Run `make check` and, for any Rust change, `make audit`. Investigate unexpected new packages, integrity changes and failing checks before merging.

After a local `cargo update`, look up the publication time of every crate version that changed in `Cargo.lock` (crates.io lists it on each version page). Revert any crate younger than seven days with `cargo update -p <crate> --precise <older version>`.

## Expediting a Critical Fix

A fix skips the wait only when the advisory is rated Critical and the repository uses an affected version.

1. Link the official advisory (GitHub Security Advisory, RustSec or the vendor's notice) in the PR. Record the affected range, the fixed version and how the vulnerable path was checked.
2. Update only the affected package to the smallest fixed version. Leave unrelated upgrades on the routine schedule.
3. Dependabot security updates ignore the cooldown, so their PRs arrive at once.
4. Run `make check` and `make audit`. Name any check that could not run in the PR.

## Verifying the Policy

- Dependabot's version update PRs show no release younger than seven days; its security update PRs show the fixed release at once.
- The weekly Security workflow (`cargo deny`) reports advisories that land after a merge, which starts the Critical path above.
