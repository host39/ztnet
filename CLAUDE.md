# Development Guidance

Before starting a substantial task, check the current [DotMCP development working agreement](https://github.com/atb00ker/dotmcp/blob/main/development/CLAUDE.md) and its linked rules and skills on the default branch. Follow the guidance relevant to the task alongside the user’s latest instructions and this repository’s instructions. If DotMCP is unavailable, use the owner’s reviewed brief and local guidance, and report the access limitation.

ZTNET is a thin layer over the official Tailscale clients, working with hosted Tailscale and self-hosted Headscale. `android/` is the upstream Tailscale Android app, synced by `scripts/sync-upstream.sh`. Read [ADR-001](docs/adr/001-upstream-and-headscale-compatibility.md) before changing anything under `android/`.

## Workspace

| Area | Local guidance |
| --- | --- |
| Product and scope | [Idea](docs/product/idea.md), [requirements](docs/product/requirements.md) and [traceability](docs/product/traceability.md) |
| Decisions | [ADRs](docs/adr/README.md) |
| Upstream app | [Upstream Android rule](.claude/rules/upstream-android.md); list every change to an upstream file in the [README](README.md#our-custom-changes) |
| Checks, sync and hooks | [Working on the repository](docs/dev.md) |
| Template conventions | [Template alignment](docs/template.md): what applies here and what does not |

Read applicable [path rules](.claude/rules/) for the files you touch. Platform scope follows [DotMCP platforms](https://github.com/atb00ker/dotmcp/blob/main/development/rules/PLATFORMS.md); releases are GitHub Actions builds and GitHub releases only.

## Local Checks

Run `make check` (markdownlint and shellcheck) before considering work done. Changes under `android/` also need upstream's own checks there; Go checks of `android/libtailscale` need the Android NDK and run in CI. If a check cannot run here, say so instead of skipping it silently.

**User-only:** `scripts/sync-upstream.sh` rewrites `android/`; run it only for sync work.
