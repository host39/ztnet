# ADR-001: Upstream Tracking and Headscale Compatibility

## Status

Accepted (recommended default from the research in #5; the owner may still change it)

## Context

ZTNET's value is a simpler member experience and a few home lab controls on top of a private network whose security the lab already relies on. The requirements ask for three things before any client or admin work starts:

- Keep the security sensitive network code current with upstream, and choose between a light layer over upstream components, a synced fork or submodule, or a Rust rewrite if protocol or security research justifies one.
- Support both hosted Tailscale and a self-hosted Headscale control server, and say what each one actually supports.
- Check whether Headscale already has an admin UI before ZTNET builds one, or a separate admin phone client.

### What the Repository Holds Today

- `apps/apk/` is the official Tailscale Android app, imported with `git subtree --squash` from `release-branch/1.106`. It has no ZTNET changes yet.
- The import was `tailscale.com v1.106.1`. Upstream had moved to `v1.106.7` on the same release branch (2026-12-16) without anything telling us, so the copy was six patch releases behind.
- `git subtree merge` needs a merge commit on `main`. The [shipping rules](../../.claude/skills/ship-change/SKILL.md) allow only rebase merges, and a rebase merge would replay the subtree's root level commit at the top of the repository.
- The workflows in `apps/apk/.github/` never run: GitHub reads workflows only from the root `.github/`. The repository has no CI of its own.

### Findings

**The upstream client already covers the member sign-in.** The Android app has a "Use an alternate server" screen ("Enter the URL of an alternate Tailscale server or your self-hosted Headscale server") and a "log in with auth key" screen (`LoginWithCustomControlURLView`, `LoginWithAuthKeyView`). The requirement "enter the server address and a token supplied by the administrator" is a simpler front for two flows upstream ships and tests, not new protocol work. Tailscale documents the same custom server option for its other clients.

**Headscale compatibility.** Headscale is a separate open source project for a single tailnet. Its stable line is 0.29 (0.29.8, 2026-11-26), with a minimum supported client of v1.80.0. 0.30.0-alpha.1 (2026-12-17) raises the minimum to v1.86.0. Our client, v1.106.x, is above both. Headscale names a minimum client version per release, not a maximum, so newer clients keep working, and a Headscale upgrade can drop old clients.

**0.30 changes the admin picture.** According to its pre-release notes:

- Headscale serves a subset of the Tailscale API at `/api/v2`, with OAuth client credentials, scoped short-lived tokens and tag limits, so tools written for hosted Tailscale work against it unchanged.
- Device approval (`node.device_approval`, off by default) holds new devices until an administrator approves them; auth keys can be preapproved.
- gRPC is removed in 0.30 and the old `/api/v1` is removed in 0.33.
- Exit routes need both `0.0.0.0/0` and `::/0` approved; grants, ACL validation, DNS, `tailscale cert` and `tailscale serve` HTTPS are covered.

**No official Headscale admin UI.** Headscale ships a CLI and an API. With device approval enabled, 0.30 serves a static `/admin` page with commands an administrator can run on the server. Community web UIs include Headplane. Hosted Tailscale has its own admin console. See [Headscale administration and member visibility](../access.md#headscale-administration-and-member-visibility) for the versioned evaluation.

**Upstream security cadence.** Tailscale publishes security bulletins often (TS-2026-002 to TS-2026-018 by December 2026), fixed in patch releases on the current stable branch. Several were in features ZTNET leaves out of scope (Tailscale SSH, the web interface, Serve, the Kubernetes operator); others were in routing and access checks that ZTNET does use. Staying on the newest patch release matters more than any feature work.

**A Rust rewrite is not justified.** Joining a tailnet needs the Tailscale control protocol, WireGuard, NAT traversal and relays (DERP), MagicDNS and the policy engine. All of it lives in Go in `tailscale.com`, gets security fixes there first, and is what the Headscale project tests against. Nothing in this research found a protocol or security gap that our own implementation would close. A rewrite would trade upstream's fixes for code no one else reviews.

## Decision

- **A thin layer over upstream, not a rewrite.** ZTNET clients stay builds of the official Tailscale clients with the smallest set of our own changes on top: the simpler member screens, the trusted network suspend (#13) and ZTNET identity (#4). Protocol, crypto, routing and policy code stays upstream's. A Rust implementation is out of scope unless later research shows a concrete security gap upstream will not fix.
- **Vendored copy, synced as linear commits.** `apps/apk/` stays a vendored copy, not a submodule (a submodule would need a fork repository to carry our changes). `scripts/sync-upstream.sh` applies the upstream diff between the recorded commit and the new one under `apps/apk/` with a three-way merge, writes the new commit to `scripts/upstream.env`, and makes one ordinary commit, so sync pull requests rebase merge like any other. Overlaps with our changes appear as normal conflict markers.
- **Newest stable patch release, quickly.** Track the newest stable release branch (even minor versions only; odd minors are unstable builds). Sync each new patch release within a week, and the same day for a security bulletin that touches a feature ZTNET ships. This change syncs `apps/apk/` to `release-branch/1.106` at `cadacfb` (`tailscale.com v1.106.7`).
- **Keep our changes listed.** README's "Our custom changes" lists every change to upstream files with its reason, and each sync checks them again. Prefer upstream mechanisms (managed configuration, existing screens) over patches.
- **Support both control servers through upstream's own options.** A ZTNET client takes a server URL and an auth key and passes them to upstream's custom control server and auth key login. Hosted Tailscale is the default server. Headscale support starts at the 0.29 stable line, and ZTNET documents the minimum client of the Headscale release it supports. ZTNET does not target a Headscale pre-release.
- **One admin API for both servers.** Admin tooling (the MCP server in #7) uses the Tailscale API shape, which hosted Tailscale serves and Headscale serves at `/api/v2` from 0.30. It authenticates with a read-only scoped OAuth client, never a full access API key. It never uses Headscale's gRPC (removed in 0.30) or `/api/v1` (removed in 0.33). For Headscale this means #7 waits for 0.30 to reach a stable release.
- **No ZTNET admin UI and no admin phone client.** Administrators use the hosted Tailscale admin console, or for Headscale its CLI plus, where a web surface is wanted, a community UI evaluated in #8. Device approval uses the server's own feature (hosted Tailscale device approval, Headscale `node.device_approval` from 0.30). Members never get admin screens.
- **Leave out risky surface by default.** ZTNET clients do not turn on Tailscale SSH, file sharing, Serve or the local web interface, which keeps several past bulletin classes out of reach.

## Consequences

### Positive

- Security fixes arrive as small, reviewable sync pull requests that rebase merge, and a missed upstream patch is a visible gap in `scripts/upstream.env`.
- Hosted Tailscale and Headscale need one client and one admin integration instead of two.
- No admin UI or admin app to build, secure and keep in step with two servers.

### Negative

- ZTNET's look and behavior are bound to upstream's UI code; large UI changes mean larger patches and more sync conflicts. Keep them small.
- Headscale admin through MCP waits for Headscale 0.30 stable. The CLI remains the default for Headscale administration.
- The sync is still a manual step until the follow-up automation exists.

## Follow-Ups

- Add root CI and a scheduled workflow that checks for a newer upstream stable release and opens a sync pull request (#20).
- #7: target the Tailscale API shape with read-only OAuth clients; Headscale side once 0.30 is stable.
- #8: evaluate a community Headscale web UI against device approval and member isolation.
- #13, #15 and #12: build on upstream clients the same way; the router component (#15) measures upstream's footprint first.
- Verify on real devices: an Android client signing in with a server URL and auth key against both hosted Tailscale and Headscale 0.29.

## Sources

- Upstream app: `apps/apk/android/src/main/res/values/strings.xml` (`custom_control_menu`, `invalidAuthKey`) and `apps/apk/android/src/main/java/com/tailscale/ipn/MainActivity.kt`.
- Headscale releases, including v0.29.8 and v0.30.0-alpha.1 notes: <https://github.com/juanfont/headscale/releases>
- Headscale web interface list: <https://juanfont.github.io/headscale/web-ui/>
- Tailscale custom coordination server setup: <https://tailscale.com/docs/how-to/set-up-custom-coordination-server>
- Tailscale security bulletins: <https://tailscale.com/security-bulletins>
- Shared device component with Headquarter: host39/headquarter ADR-006 and #3.
