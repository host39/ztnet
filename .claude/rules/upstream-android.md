---
paths:
  - "apps/apk/**"
  - "scripts/sync-upstream.sh"
  - "scripts/upstream.env"
---

# Upstream Android Tree

`apps/apk/` is the official Tailscale Android app, synced from upstream ([ADR-001](../../docs/adr/001-upstream-and-headscale-compatibility.md)). Keep it as close to upstream as possible.

- Bring in new upstream releases only with `scripts/sync-upstream.sh`, as one linear commit. Never edit `scripts/upstream.env` by hand.
- Prefer no change to an upstream file. When one is needed, keep it small and list it under "Our Custom Changes" in the [README](../../README.md) with its reason, in the same pull request.
- Leave upstream code style, Markdown, licenses and tooling under `apps/apk/` as upstream has them. Root conventions (rules, Markdown lint, editor settings) apply outside `apps/apk/` only.
- New files of our own there start with `Copyright (c) ZTNET contributors` and `SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0`. Upstream files keep Tailscale's header, also where we change them.
- Workflows under `apps/apk/.github/` never run; root CI lives in `.github/` at the repository root.
