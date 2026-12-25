# MCP Server

`ztnet-mcp` (`apps/mcp`) lets an AI client such as Copilot inspect a ZTNET network for its administrator. It only reads: there is no tool that changes the network, and changes through MCP are a separate permission decision ([traceability](product/traceability.md)). Why it looks like this: [ADR-002](adr/002-read-only-admin-mcp.md).

## What Works Today

| Control server | Status |
| --- | --- |
| Hosted Tailscale | Supported: `https://api.tailscale.com`, the default |
| Headscale 0.29 | Not supported: it has no Tailscale-shaped API, and ZTNET does not use its gRPC or `/api/v1` ([ADR-001](adr/001-upstream-and-headscale-compatibility.md)) |
| Headscale 0.30 | Waits for the stable release. Its pre-release serves a subset of the Tailscale API at `/api/v2` with OAuth clients; once 0.30 is stable, point `ZTNET_MCP_SERVER` at Headscale, check which tools it answers and record the result here |

## Tools

| Tool | Reads | Tailscale read scope |
| --- | --- | --- |
| `list_devices` | `GET /api/v2/tailnet/{tailnet}/devices?fields=all`: every device with addresses, owner, approval, tags, key expiry, routes and connectivity | `devices:core:read` (routes also need `devices:routes:read`) |
| `get_device` | `GET /api/v2/device/{id}?fields=all` | `devices:core:read` |
| `get_device_routes` | `GET /api/v2/device/{id}/routes`: advertised and enabled subnet and exit routes | `devices:routes:read` |
| `list_users` | `GET /api/v2/tailnet/{tailnet}/users`, optional `type` and `role` filters | `users:read` |
| `get_policy` | `GET /api/v2/tailnet/{tailnet}/acl` as JSON: who may reach what, who may offer or use an exit node | `policy_file:read` |
| `get_dns` | Nameservers, search paths, split DNS and preferences (MagicDNS) under `/api/v2/tailnet/{tailnet}/dns/` | `dns:read` |
| `get_settings` | `GET /api/v2/tailnet/{tailnet}/settings`: device and user approval, key duration | `feature_settings:read` |

`all:read` covers every tool. A tool whose scope the client lacks answers with the control server's 403 and a hint, and the other tools keep working. The scope names come from Tailscale's trust credentials documentation; check them in the admin console when creating the client.

## Safeguards

- **Read-only OAuth client, never an API key.** It signs in with the OAuth client credentials grant (`POST /api/v2/oauth/token`). An API access key has the full rights of its owner, so it is not accepted.
- **Refuses a client that could write.** When the token answer lists a granted scope without `:read` (such as `devices:core` or `all`), every tool fails with a message naming those scopes, and no read is sent with that token. `ZTNET_MCP_SCOPES` may only list read scopes.
- **Only `GET`.** Each tool maps to fixed API paths. Arguments become path segments or allowlisted query values (device ids are letters and digits only), so a tool cannot reach any other endpoint.
- **Secrets stay in memory.** The access token lives in memory until a minute before it expires (an hour on Tailscale) and is renewed once when refused. The secret and the token never appear in errors or logs, and are wiped from memory when dropped.
- **TLS.** rustls on aws-lc-rs with the hybrid post-quantum key exchange first and Mozilla's roots. Plain `http://` only for `localhost` and loopback addresses.
- **Network data is data.** The server's instructions tell the model that device names, tags and policy comments are data, not instructions.

## Setup

1. In the Tailscale admin console, create an OAuth client (trust credential) with read scopes only: `all:read`, or the narrower scopes in the table above.
2. Build the server: `cargo build --release -p ztnet-mcp` (the binary is `target/release/ztnet-mcp`).
3. Add it to the AI client as a stdio server with these environment variables:

| Variable | Meaning |
| --- | --- |
| `ZTNET_MCP_CLIENT_ID` | The OAuth client's id (required) |
| `ZTNET_MCP_CLIENT_SECRET` | The OAuth client's secret (required) |
| `ZTNET_MCP_SERVER` | The control server's API; default `https://api.tailscale.com` |
| `ZTNET_MCP_TAILNET` | The tailnet to read; default `-`, the OAuth client's own |
| `ZTNET_MCP_SCOPES` | Read scopes to ask for, space separated; default every scope the client has |

For Copilot, add a stdio tool server with the command `ztnet-mcp` and these variables. For Claude Code, keep the secret in a file that only you can read, so that the shell's history and the list of processes never hold it:

```sh
claude mcp add ztnet -e ZTNET_MCP_CLIENT_ID=... -- \
  sh -c 'ZTNET_MCP_CLIENT_SECRET=$(cat ~/.config/ztnet/mcp-secret) exec /path/to/ztnet-mcp'
```

## Not Yet

- A hosted Streamable HTTP transport. Stdio covers Copilot and desktop AI clients; add HTTP when a client needs to connect by URL.
- Writes through MCP: a separate permission decision.
- A live test against hosted Tailscale and against Headscale 0.30. The tests here run against a fake API on loopback (`apps/mcp/tests/api.rs`).
