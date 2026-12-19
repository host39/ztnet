# ZTNET

ZTNET is a simple private network for a home lab, built as a thin layer over the official Tailscale clients. It works with hosted Tailscale and with a self-hosted Headscale server. We keep in sync with every upstream stable release and add only small changes of our own on top. Why and how: [ADR-001](docs/adr/001-upstream-and-headscale-compatibility.md).

## Repository Layout

| Path | What it is |
| --- | --- |
| `android/` | The official Tailscale Android app, plus our custom changes. A vendored copy, synced by the script below. |
| `scripts/sync-upstream.sh` | Applies a newer upstream release to `android/` as one linear commit. |
| `scripts/upstream.env` | The upstream commit `android/` is based on. |
| `docs/adr/` | Architecture decisions. |
| `docs/dev.md` | Checks, upstream sync and Git hooks for working on the repository. |
| `docs/template.md` | Which shared template conventions apply here. |
| `hooks/`, `scripts/delete-merged-branch` | Push guard and safe local branch cleanup. |
| `docs/product/` | Product idea, requirements and how each requirement maps to an issue. |
| `README.md` | This file. The source of truth for what we have changed and why. |

## Current Upstream Version

`scripts/upstream.env` records the upstream branch and commit. Today that is `release-branch/1.106` at `cadacfb`, with `tailscale.com v1.106.7`. Run `scripts/sync-upstream.sh` for each new stable patch release, within a week, or the same day for a security bulletin that affects a feature we ship.

## Our Custom Changes

None yet. List every change to an upstream file here with its reason, and confirm each one after a sync.
