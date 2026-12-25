# CLAUDE.md

Before starting a substantial task, check the current [DotMCP development working agreement](https://github.com/atb00ker/dotmcp/blob/main/development/CLAUDE.md) and its linked rules and skills on the default branch. Follow the guidance relevant to the task alongside the user’s latest instructions and this repository’s instructions. If DotMCP is unavailable, use the owner’s reviewed brief and local guidance, and report the access limitation.

ZTNET is a thin layer over the official Tailscale clients, working with hosted Tailscale and self-hosted Headscale. `apps/apk/` is the upstream Tailscale Android app, synced by `scripts/sync-upstream.sh`. Read [ADR-001](docs/adr/001-upstream-and-headscale-compatibility.md) before changing anything under `apps/apk/`.

## Workspace

| Area | Local guidance |
| --- | --- |
| Product and scope | [Idea](docs/product/idea.md), [requirements](docs/product/requirements.md) and [traceability](docs/product/traceability.md) |
| Decisions | [ADRs](docs/adr/README.md) |
| Upstream app | [Upstream Android rule](.claude/rules/upstream-android.md); list every change to an upstream file in the [README](README.md#our-custom-changes) |
| Security review | [ZTNET security review](.claude/skills/ztnet-security-review/SKILL.md) |
| Apps, checks, sync and hooks | [Working on the repository](docs/dev.md) and [Rust imports and logging](.claude/rules/rust-imports.md) |
| Maintenance | [Dependency updates](docs/dependency-updates.md) and [template conventions](docs/template.md): what applies here and what does not |

Read applicable [path rules](.claude/rules/) for the files you touch. Platform scope follows [DotMCP platforms](https://github.com/atb00ker/dotmcp/blob/main/development/rules/PLATFORMS.md); releases are GitHub Actions builds and GitHub releases only.

## Local Checks

Select checks using [DotMCP's verification guidance](https://github.com/atb00ker/dotmcp/blob/main/development/skills/run-checks/SKILL.md) and the repository's [CI path selection](scripts/ci-scope.sh). Run commands from the repository root.

| Change | Commands |
| --- | --- |
| Markdown, rules or skills | `npx --yes markdownlint-cli2@0.25.0` (`.claude/` included). Verify changed links and examples. |
| Shell scripts and hooks | `bash scripts/lint-shell.sh` (ShellCheck 0.10 or newer, for the BusyBox dialect) |
| Rust | `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `bash scripts/lint-rust-imports.sh`, `cargo test --workspace` |
| Windows (`packages/windows`, `apps/firewall/src/windows`, `apps/exe`) | `cargo clippy -p ztnet-firewall -p ztnet-windows --all-targets --target x86_64-pc-windows-gnu -- -D warnings` (needs mingw-w64). The installer and `scripts/test-windows.ps1` run on Windows and in CI. |
| macOS (`apps/firewall/src/macos`, `apps/dca/shell/src/macos`, `apps/dmg`) | On a Mac or in CI: `bash scripts/macos-dmg.sh` and `scripts/test-macos.sh` ([guide](docs/macos.md#working-on-it)) |
| `apps/apk/` | Upstream's own checks there. Go checks of `apps/apk/libtailscale` need the Android NDK and run in CI. |
| CI path selection | `bash scripts/test-ci-scope.sh` |
| Integrated workspace or dependency changes | `make check` formats files and runs lint and tests of everything outside `apps/apk/`. After a dependency change, `make audit` checks advisories, licenses and sources against [`deny.toml`](deny.toml); the Security workflow runs it too. |

Run `make check` before considering work done. If a check cannot run here, say so instead of skipping it silently. Use `make help` to list the targets; the tests that need root or Docker are in [the dev guide](docs/dev.md#checks).

## ZTNET Rules

- Keep `apps/apk/` as close to upstream as possible ([upstream Android rule](.claude/rules/upstream-android.md)).

## Local Safeguards

- [Claude permissions](.claude/settings.json) govern local commands. `scripts/sync-upstream.sh` rewrites `apps/apk/`; it is user-only outside sync work.
- The [push guard](hooks/pre-push) is turned on once per clone with `git config --local core.hooksPath hooks`. Refresh the cached default after a branch change with `git remote set-head origin --auto`. The [local deletion helper](scripts/delete-merged-branch) requires verified ancestry. Follow [DotMCP shipping](https://github.com/atb00ker/dotmcp/blob/main/development/skills/ship-change/SKILL.md) for rebased changes.
