# Working on the Repository

The root builds one Rust app, `ztnet-mcp` in `apps/mcp` ([docs/mcp.md](mcp.md)). `android/` is the upstream Tailscale Android app with its own Makefile, Gradle and Go tooling ([ADR-001](adr/001-upstream-and-headscale-compatibility.md)). The root holds the sync script, docs and the checks below.

## Checks

| Command | Checks | Needs |
| --- | --- | --- |
| `make lint-markdown` | markdownlint on the root Markdown and `.claude/` rules (`.markdownlint.json`, paths in `.markdownlint-cli2.jsonc`) | Node.js (`npx`) |
| `make lint-shell` | shellcheck on `scripts/` and `hooks/` | `shellcheck` |
| `make lint-rust` | rustfmt, Clippy (`-D warnings`) and the `super::` part of `.claude/rules/rust-imports.md` on the Cargo workspace | Rust stable (`rust-toolchain.toml`) |
| `make test` | `cargo test --workspace`, including the MCP server against a fake API | Rust stable |
| `make lint` / `make check` | Markdown, shell and Rust lint; `check` adds the tests | All of the above |

`android/` is checked with upstream's own tooling. Go vet and tests for `android/libtailscale` need the Android NDK headers, so they run in root CI with the Android toolchain ([#20](https://github.com/host39/ztnet/issues/20)), not in `make check`.

## Upstream Sync

Run `scripts/sync-upstream.sh` from a clean tree to move `android/` to the newest stable upstream release. It writes one linear commit and updates `scripts/upstream.env`. Resolve any conflict markers, then confirm each entry under "Our Custom Changes" in the [README](../README.md).

## Git Hooks

`hooks/pre-push` refuses pushes that delete `main` or the remote's default branch. Turn it on once per clone, and refresh the cached default after a default branch change:

```sh
git config --local core.hooksPath hooks
git remote set-head origin --auto
```

`scripts/delete-merged-branch <branch>` deletes a local branch only when it is merged into the default branch. Both come from the [DotMCP hooks](https://github.com/atb00ker/dotmcp/tree/main/development/hooks); compare them with `cmp` before syncing changes.
