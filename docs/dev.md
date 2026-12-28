# Working on the Repository

The root builds the desktop app in `apps/dca`, short for desktop computer application ([docs/desktop.md](desktop.md)) and its Windows installer in `apps/exe` ([docs/windows.md](windows.md)) and macOS disk image in `apps/dmg` ([docs/macos.md](macos.md)), two Rust apps, `ztnet-mcp` in `apps/mcp` ([docs/mcp.md](mcp.md)) and the firewall helper `ztnet-firewalld` in `apps/firewall` ([docs/firewall.md](firewall.md)), the `ztnet` Linux package from `apps/linux` ([docs/linux.md](linux.md)), the reference access policy in `spec/policy` ([docs/access.md](access.md)), the ProtonVPN exit node recipe in `apps/exit` ([docs/exit-proton.md](exit-proton.md)) and the `ztnet` OpenWrt package from `apps/openwrt` ([docs/openwrt.md](openwrt.md)). `apps/apk/` is the upstream Tailscale Android app with its own Makefile, Gradle and Go tooling ([ADR-001](adr/001-upstream-and-headscale-compatibility.md)). The root holds the sync script, docs and the checks below.

## Checks

| Command | Checks | Needs |
| --- | --- | --- |
| `npx --yes markdownlint-cli2@0.25.0` | markdownlint on the root Markdown and `.claude/` rules (`.markdownlint.json`, paths in `.markdownlint-cli2.jsonc`) | Node.js (`npx`) |
| `bash scripts/lint-shell.sh` | ShellCheck on `scripts/` and `hooks/`, and as BusyBox `sh` on `apps/openwrt/files/` and `apps/exit/` | ShellCheck 0.10 or newer |
| `make test` | `cargo test --workspace`, including the MCP server against a fake API, `scripts/test-sync-upstream.sh` (the sync script against a throwaway upstream) and `scripts/test-trusted.sh --vectors-only` (the trusted network decisions in `ztnet`) | Rust stable (`rust-toolchain.toml`), git, jq |
| `make audit` | `cargo deny` on both Cargo workspaces: advisories, licenses and sources (`deny.toml`) | cargo-deny, network |
| `make desktop` | The desktop app: Biome, TypeScript, the page's tests and build, and the shell's format, Clippy and tests ([docs/desktop.md](desktop.md)). Apart from `make check`, because only this app needs them | Node.js, pnpm (`pnpm install` in `apps/dca`), WebKitGTK |
| `scripts/test-desktop.sh <ztnet-desktop.deb>` | The desktop app's package and window on a virtual screen with stand-in services | WebKitGTK, Xvfb, xdotool, dbus-run-session, Python 3 |
| `pwsh scripts/test-windows.ps1 <setup.exe> <headscale.exe> [folder]` | The Windows installer, firewall, network and uninstaller with real connections ([docs/windows.md](windows.md)) | A throwaway Windows computer, administrator, the internet, Python 3, openssl |
| `bash scripts/test-macos.sh <dmg> <folder with headscale and tailscaled> [folder]` | The macOS app and its command with real connections ([docs/macos.md](macos.md)) | A throwaway Mac with someone signed in, sudo, Python 3, openssl |
| `make check` | Formats Rust and Markdown (it writes), runs ShellCheck, Clippy (`-D warnings`), `scripts/lint-rust-imports.sh` and `make test` | All of the above but cargo-deny |
| `scripts/test-linux-package.sh <agent.deb> <ztnet-firewalld> [image]` | The `ztnet` package in a clean Debian or Ubuntu container with a stand-in `tailscale` package and hub ([docs/linux.md](linux.md)) | Docker, a Headquarter agent `.deb`, a helper build |
| `sudo scripts/test-openwrt.sh <ztnet x86_64 apk> <tailscaled> <headscale> [headquarter-agent x86_64 apk] [proton-pack files, wireguard directory]` | The OpenWrt package in a booted OpenWrt 25.12 container with a local Headscale, a tailnet device and a LAN device, with an agent package the Headquarter bundle, and with proton-pack's files one network through a stand-in Proton server ([docs/openwrt.md](openwrt.md)) | Root, Docker, `/dev/net/tun`, iproute2, a Headscale binary |
| `sudo scripts/test-policy.sh <tailscaled> <tailscale> <headscale> <ztnet-firewalld>` | The reference access policy on a local Headscale with five real devices in network namespaces: allowed and denied paths, exit permissions, LAN access through an exit ([docs/access.md](access.md)), and the desktop app's connection ([docs/desktop.md](desktop.md)) | Root, `/dev/net/tun`, iproute2, curl, jq, Python 3, upstream `tailscaled` and `tailscale`, a Headscale binary |
| `sudo scripts/test-exit-proton.sh <docker\|podman> <tailscaled> <tailscale> <headscale>` | The ProtonVPN exit node recipe with a stand-in Proton server, a local Headscale and two real devices: traffic paths, withdrawal and no leak when the tunnel fails ([docs/exit-proton.md](exit-proton.md)); about five minutes | What `test-policy.sh` needs, Docker with Compose or Podman with systemd, a `proton-pack` image in it, kernel WireGuard, `wg` |
| `sudo scripts/test-trusted.sh` | Pause on trusted networks in `ztnet` with stand-ins and a local TLS server as the router ([docs/trusted-networks.md](trusted-networks.md)) | Root, jq, openssl |
| `sudo scripts/test-firewall.sh <ztnet-firewalld>` | The firewall helper in a network namespace with stand-in apps, a stand-in for a rootless container, LAN, tailnet and internet ([docs/firewall.md](firewall.md)) | Root, cgroup v2, kernel 5.13 or later, nftables, Python 3, pasta (package `passt`) |
| `sudo scripts/test-backup.sh <ztnet-firewalld>` | `ztnet backup` and `ztnet restore` with the real firewall helper and a stand-in for tailscaled's local API ([docs/backup.md](backup.md)) | What `test-firewall.sh` needs, jq |

`apps/apk/` is checked with upstream's own tooling. Building `apps/apk/libtailscale` needs the Android NDK headers, so it runs in root CI, not in `make check`. Root CI builds it rather than running Go vet, because vet also type-checks its test files, which upstream never builds and which do not compile at the current release.

## CI

GitHub reads workflows only from the root `.github/`, so upstream's `apps/apk/.github/` workflows never run here.

The `CI scope` job (`scripts/ci-scope.sh`, tested by `scripts/test-ci-scope.sh`) picks the jobs from the changed paths: a Markdown-only change runs markdownlint alone, the Android jobs run only for `apps/apk/`, `spec/` and their two scripts, and a path the script does not know, or a manual run, runs everything.

| Workflow | When | What |
| --- | --- | --- |
| `.github/workflows/code-quality.yml` | Pull requests, pushes to `main`, manual | markdownlint, `cargo fmt --check`, ShellCheck, Clippy, the import check, `make test` and `sudo scripts/test-trusted.sh`; in `apps/apk/`: `go mod tidy` is clean, Go vet and tests of every package but `libtailscale` (upstream's `make go-test` split), and a build of `libtailscale` for `android/arm64` with the runner's Android NDK |
| `.github/workflows/code-quality.yml`, job Linux package | The same events | Builds the firewall helper for musl and the Headquarter agent `.deb` from the commit in `HEADQUARTER_COMMIT`, and runs `scripts/test-linux-package.sh` on `debian:trixie` and `ubuntu:24.04` (`amd64`) and on `debian:trixie` on an `arm64` runner |
| `.github/workflows/code-quality.yml`, job Firewall helper | The same events | Builds `ztnet-firewalld` and runs `scripts/test-firewall.sh` and `scripts/test-backup.sh` as root on `ubuntu-latest` |
| `.github/workflows/code-quality.yml`, job OpenWrt router | The same events | Builds the router binary for every architecture and prints the sizes, runs the MIPS builds under QEMU, builds the `x86_64` package and a Headquarter agent package from a fixed commit, and runs `scripts/test-openwrt.sh` with Headscale 0.29.8 |
| `.github/workflows/code-quality.yml`, job Access policy | The same events | Builds upstream `tailscaled` and `tailscale` at the `tailscale.com` version in `apps/apk/go.mod` and Headscale 0.29.8, and the firewall helper, and runs `scripts/test-policy.sh` as root |
| `.github/workflows/code-quality.yml`, job Linux desktop app | The same events | Runs `make desktop`, builds `ztnet-desktop` on Ubuntu 24.04, runs `scripts/test-desktop.sh` on it and keeps the package and a screenshot |
| `.github/workflows/code-quality.yml`, job Windows app and firewall | The same events, while `ENABLE_EXE` is `true` | Clippy and tests of the firewall, `packages/windows` and the window on `windows-latest`, builds the installer with `scripts/windows-exe.ps1`, runs `scripts/test-windows.ps1` with Headscale 0.29.8 and keeps the installer and a screenshot |
| `.github/workflows/code-quality.yml`, job macOS app | The same events, while `ENABLE_DMG` is `true` | Clippy and tests of `ztnet` and the window on Apple silicon and Intel, builds the disk image with `scripts/macos-dmg.sh`, runs `scripts/test-macos.sh` with upstream `tailscaled` and Headscale 0.29.8 and keeps the disk image and a screenshot |
| `.github/workflows/code-quality.yml`, job ProtonVPN exit node | The same events | Builds the same binaries as Access policy and the proton-pack image from the commit in `PROTON_PACK_COMMIT`, and runs `scripts/test-exit-proton.sh` as root, once on Docker and once on Podman with Docker stopped |
| `.github/workflows/security.yml` | Pull requests, pushes to `main`, weekly, manual | `cargo deny` with `deny.toml` and [zizmor](https://docs.zizmor.sh/) on the workflows |
| `.github/workflows/upstream-sync.yml` | Daily 06:17 UTC, manual | Runs `scripts/sync-upstream.sh` on `main` and opens one pull request from `upstream-sync/<commit>` when upstream has a newer stable release; does nothing when `apps/apk/` is current. When the branch waits without its pull request or CI run, the next run adds them (`scripts/open-sync-pr.sh`) and ends red until it can; a closed pull request is not opened again |

The Windows and macOS jobs are switched off until shortly before the release, because their runners are slow and scarce. The repository variables `ENABLE_EXE` (Windows) and `ENABLE_DMG` (macOS, Apple silicon and Intel) turn them on with the value `true`. Keep the code for both working meanwhile, and say in the pull request what did not run.

A sync that conflicts with our changes is committed with its conflict markers into a draft pull request that lists the files; resolve them on that branch. A newer sync closes the older open sync pull request with a link to the new one. Pull requests opened with `GITHUB_TOKEN` start no workflows, so the sync workflow dispatches `code-quality.yml` on its branch. Opening the pull request needs "Allow GitHub Actions to create and approve pull requests" under the repository's Actions settings.

## Upstream Sync

Run `scripts/sync-upstream.sh` from a clean tree to move `apps/apk/` to the newest stable upstream release, or let the daily workflow open the pull request. It writes one linear commit and updates `scripts/upstream.env`. It exits 2 when the upstream diff conflicts with our changes. Resolve any conflict markers, then confirm each entry under "Our Custom Changes" in the [README](../README.md).

## Git Hooks

`hooks/pre-push` refuses pushes that delete `main` or the remote's default branch. Turn it on once per clone, and refresh the cached default after a default branch change:

```sh
git config --local core.hooksPath hooks
git remote set-head origin --auto
```

`scripts/delete-merged-branch <branch>` deletes a local branch only when it is merged into the default branch. Both come from the [DotMCP hooks](https://github.com/atb00ker/dotmcp/tree/main/development/hooks); compare them with `cmp` before syncing changes.
