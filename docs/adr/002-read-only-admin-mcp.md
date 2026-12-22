# ADR-002: Read-Only Administration Through MCP

## Status

Accepted (default taken for #7; the owner may still change it)

## Context

The requirements ask for an admin-facing service Copilot can use for read-only inspection first, with writes as a separate permission decision. [ADR-001](001-upstream-and-headscale-compatibility.md) settles the interface: one admin integration in the Tailscale API shape for both control servers, a read-only scoped OAuth client and never a full access API key, never Headscale's gRPC or `/api/v1`. Hosted Tailscale serves that API today. Headscale serves it at `/api/v2` from 0.30, which was still a pre-release (0.30.0-alpha.1, 2026-12-17) when this was written.

ZTNET had no code of its own outside the vendored `apps/apk/` tree. Community Tailscale MCP servers exist, but they are third-party code holding an admin credential, several offer write tools, and none refuses a client that can write.

## Decision

- **A small MCP server of our own, `ztnet-mcp`, in Rust** (`apps/mcp`, a Cargo workspace at the root), following the Headquarter and Taskies MCP servers: stdio transport, hand-written JSON-RPC, hyper and rustls on aws-lc-rs with the hybrid post-quantum key exchange first. Rust matches the owner's other servers and keeps the binary self-contained.
- **Tailscale API shape only.** Seven read tools over fixed `GET` paths: devices, one device, device routes, users, the policy file, DNS and tailnet settings. Hosted Tailscale is the default server; any server with the same API (Headscale 0.30) is a setting.
- **Read-only by construction.** It signs in with the OAuth client credentials grant, refuses a token whose granted scopes include one that is not a read scope, asks only for read scopes when told which to ask for, and sends no request other than `GET`.
- **Configuration from the environment**, so Copilot's stdio tool servers and other MCP hosts can start it without a profile file.
- **Headscale waits.** Nothing targets Headscale 0.29 or the 0.30 pre-release. Once 0.30 is stable, test the tools against its `/api/v2` and record which ones it answers in `docs/mcp.md`.

## Consequences

### Positive

- One server and one credential type for both control servers, with no admin UI to build.
- A leaked MCP configuration exposes a read-only credential, and a mistakenly broad client is refused before it is used.

### Negative

- ZTNET now holds a small amount of Rust beside the upstream Android tree, with its own checks in `make check`.
- Headscale administration through MCP is unavailable until Headscale 0.30 is stable.
- Hosted Tailscale and Headscale behavior are untested against live servers; the tests use a fake API.

## Follow-Ups

- Live check against hosted Tailscale with a read-only OAuth client.
- Headscale 0.30 stable: test the tools, document gaps.
- Root CI (#20) runs `make check`, which now includes `cargo` checks.
- Writes through MCP: a separate decision, with explicit per-tool permission.
