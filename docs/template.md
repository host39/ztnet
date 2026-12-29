# Template Alignment

ZTNET is a thin layer over the official Tailscale clients ([ADR-001](adr/001-upstream-and-headscale-compatibility.md)): Kotlin and Go under `apps/apk/`, two small Rust apps (`apps/mcp`, [ADR-002](adr/002-read-only-admin-mcp.md), and `apps/device`, [ADR-003](adr/003-firewall-enforcement.md)), no API server and no web app of its own. The [RustInit template](https://github.com/atb00ker/template-rust-init) scaffolds a Rust API with a React web app, so it is not used to scaffold this repository. Only its repository-wide conventions apply. This page records each one.

## Applied

| Convention | Here |
| --- | --- |
| Agent entry points | `CLAUDE.md` and `AGENTS.md` point to the [local working agreement](../.claude/DEVELOPMENT.md). `CLAUDE.md` maps it to this repository |
| Claude Code permissions | `.claude/settings.json`: checks allowed, the upstream sync and dependency changes ask first |
| Markdown rules | `.claude/rules/markdown-title-case.md`, `.claude/rules/markdown-tables.md`, enforced by `.markdownlint.json` |
| Path rule for the code we own | `.claude/rules/upstream-android.md` (ZTNET's own: how to change the vendored tree) |
| Editor settings | `.editorconfig`, outside `apps/apk/` |
| Ignored files | Root `.gitignore` for editor, OS and Claude Code personal files; `apps/apk/.gitignore` covers builds |
| Push guard and branch cleanup | `hooks/pre-push`, `scripts/delete-merged-branch` set up as in [the dev guide](dev.md#git-hooks) (no Husky, as there is no Node.js workspace) |
| Make targets | Root `Makefile` with `help`, `test`, `audit` and `check` |
| CI | `code-quality.yml` with a `CI scope` job (`scripts/ci-scope.sh`), and `security.yml` with `cargo deny` (`deny.toml`) and zizmor |
| Dependency updates | Dependabot for the root Cargo workspace and GitHub Actions without a release wait until the first stable release ([dependency updates](dependency-updates.md)) |
| ADRs | `docs/adr/` with an index |
| Cargo workspace, lints and toolchain | Root `Cargo.toml` (shared dependency versions and the template's Clippy lints), `rust-toolchain.toml`, `rustfmt.toml`, for `apps/` only |
| Rust imports and logging | `.claude/rules/rust-imports.md` (imports, `tracing` with dotted keys), checked by `scripts/lint-rust-imports.sh` |

## Not Applicable

| Template Part | Why |
| --- | --- |
| `packages/core`, `packages/database`, contracts, boundaries | The only Rust is a small MCP client and a firewall helper; the domain lives in upstream Tailscale and the control server |
| axum API, SQLx migrations, Postgres, Docker image, Bruno tests | No API server or database in ZTNET; the control server is Tailscale or Headscale |
| React web app, Biome, pnpm, page titles, shared CSS, illustrations | No web app ([ADR-001](adr/001-upstream-and-headscale-compatibility.md): no ZTNET admin UI) |
| RSAuth integration | Sign-in is the control server's, through the upstream app |
| Tauri shells | The Android app is upstream's native app |
| TypeScript rules, `DomainError` messages | No TypeScript and no domain layer |
| Version bump skill and migration hook | Versions follow the upstream release recorded in `scripts/upstream.env` |
| Template `LICENSE` | The root `LICENSE` covers ZTNET's own files; `apps/apk/` keeps upstream's BSD 3-Clause `LICENSE` and `PATENTS` |

## Handled Elsewhere

| Template Part | Where |
| --- | --- |
| Brand kit (`docs/brand/`) | When ZTNET gets a brand kit |
