# ZTNET on Linux

The `ztnet` package joins a Debian, Ubuntu or Raspberry Pi OS machine to the private network in one step and, when the person asks for it, adds the Headquarter device agent in the same step (#27). It follows [ADR-001](adr/001-upstream-and-headscale-compatibility.md) (the official Tailscale client is the network component) and Headquarter's [ADR-006](https://github.com/host39/headquarter/blob/main/docs/adr/006-shared-device-component-with-ztnet.md) (ZTNET owns the bundle, Headquarter owns the agent). It pauses the network on trusted networks ([docs/trusted-networks.md](trusted-networks.md), #13). `ztnet backup` and `ztnet restore` save and bring back the configuration ([docs/backup.md](backup.md), #52). The window and tray menu are a package of their own, `ztnet-desktop` ([docs/desktop.md](desktop.md), #12).

## What the Package Holds

| Path | What it is |
| --- | --- |
| `/usr/bin/ztnet` | The setup command, from `apps/linux/ztnet` |
| `/usr/libexec/ztnet/ztnet-device` | The desktop network helper and backup commands from `apps/device` |
| `/usr/lib/systemd/system/ztnet-desktop.socket`, `ztnet-desktop@.service` | The desktop app's way to the network, started only while something connects ([desktop.md](desktop.md)) |
| `/usr/lib/NetworkManager/dispatcher.d/90-ztnet-trusted` | Runs `ztnet trusted check` after each connection change ([trusted-networks.md](trusted-networks.md), #13) |
| `/usr/share/ztnet/headquarter-agent.pin` | The Headquarter agent release this package bundles, from `apps/linux/headquarter-agent.pin` |

The package supports `amd64` and `arm64`. It creates the `ztnet` group, adds the installing user when invoked through sudo and starts the desktop socket. It depends on Tailscale, openssl, curl and iproute2. Headquarter is optional.

## Optional Firewall

Install [Palladium](https://github.com/atb00ker/palladium) separately to restrict network access by application. The Linux ZTNET package provides private networking without a firewall service. Backups include Palladium's rules when its service is running.

Run `ztnet firewall status` as a user allowed to read the local Palladium socket. It prints JSON with `on` and `enforcing`, plus `status_revision` when the service provides one. Versioned services require the `status.read` grant. This works with the optional Palladium web server disabled and needs no Headquarter enrollment.

In **Settings → Optional Integrations → Containers**, the desktop reads container policy from Palladium's local version 2 API. This view requires `policy.read` and a service that supplies status revisions. Host status also requires `status.read`. Compare the target IDs when names repeat. A saved rule or pending change does not mean Palladium enforces it. The view is read-only and shows offline rules even when inventory is unavailable. Use **Rules** for application edits.

Under **Activity**, open **Device History** to read the records Palladium retains on this device. This requires `activity.read` and a service with incremental Activity support. Destinations require `destinations.read`. Search and filter on the device, use **Older Page** to browse earlier records, or **Refresh** to return to the newest page. Switching away clears the temporary view. **Blocked Attempts** remains available with the existing application controls. The sidebar's **Activity** page shows connection changes.

Upgrading removes the retired ZTNET firewall table. If you kept custom rules, copy `/etc/ztnet/firewall.json` before purging ZTNET. After starting the Palladium firewall service, use Palladium's import tools or review and apply the old rule document with `sudo palladium-firewalld set /etc/ztnet/firewall.json`. Palladium keeps its own rule file. Review the rules before replacing any rules you already saved in Palladium.

## Setup

```sh
sudo apt install ./ztnet_<version>_<arch>.deb          # after adding Tailscale's apt repository
sudo ztnet setup --login-server https://headscale.example.lan --auth-key-file - < auth-key
```

Leave out `--login-server` for hosted Tailscale. With Headquarter as well:

```sh
sudo ztnet setup --login-server https://headscale.example.lan --auth-key-file auth-key \
  --hub hub.example.lan:3443 --enroll-token-file - < token
```

| Option | Meaning |
| --- | --- |
| `--auth-key-file <path\|->` | The network auth key, from a file or standard input |
| `--login-server <url>` | The Headscale server; left out for hosted Tailscale |
| `--hub <host:port>` | The Headquarter hub's device listener |
| `--enroll-token-file <path\|->` | The Headquarter enrollment token from the portal, from a file or standard input |
| `--agent-package <file>` | Install the agent from this `.deb` instead of downloading it (offline machines, tests); it must still match the pin |

Secrets are never arguments, so they stay out of shell history and process lists; only one of the two can come from standard input. A key read from standard input waits in a private temporary directory that is removed when setup ends.

Setup runs these steps, stopping at the first failure:

1. **Network.** `tailscale up --auth-key=file:<path> [--login-server=<url>]`, so the key never appears in `tailscale`'s arguments either, then `tailscale set --exit-node-allow-lan-access=true`, so the LAN stays reachable while an exit node is in use ([docs/access.md](access.md)). The network comes first because the hub may be reachable only over it.
2. **Agent package**, only with `--hub`. It downloads `headquarter-agent_<version>_<arch>.deb` of the pinned release from Headquarter's GitHub release (or takes `--agent-package`), checks its SHA-256 against the pin for this machine's architecture, verifies the package name, version and architecture, and installs it with `apt-get`, which brings its dependencies. If dpkg reports the matching version and architecture as installed, setup reuses it without a download. An explicit `--agent-package` still goes through verification.
3. **Agent config.** Writes `/etc/headquarter-agent/config.json` with the hub (`0640 root:headquarter-agent`), or keeps an existing one.
4. **Enrollment.** Checks enrollment using the agent's own status command. Setup keeps existing enrollment, including a custom state directory. If status cannot be read, setup reports the problem before enrolling. For a fresh agent it runs `headquarter-agent enroll` as the agent's own user with the token on standard input.
5. **Service.** Setup enables and starts `headquarter-agent.service` and checks that systemd reports it active. If you relocate agent state, the unit's start condition and writable directories must point to the relocated state.

Running setup again with the same options is safe: `tailscale up` with unchanged settings changes nothing, and the agent keeps its config and enrollment.

## Two Processes, Two Identities

`tailscaled` keeps the tailnet node key, and the agent keeps its Headquarter device key in `/var/lib/headquarter-agent` (mode `0700`, its own user). `ztnet setup` hands each token to its own program and reads neither key. The agent reports the network's state as `net.tailnet` from `tailscaled`'s local status socket, which never exposes the node key.

The bundled agent is Headquarter's released package, unchanged, so it offers every source a Headquarter-only install offers, system logs included: the systemd journal (`logs.journal`, which also carries `tailscaled`'s own lines), Docker and Podman logs and added file paths. The device config allows them by default; the owner shares each one on the hub.

## The Pinned Agent Release

`apps/linux/headquarter-agent.pin` names the version and each architecture's SHA-256 (`amd64`, `arm64`, `armhf`), taken from the `release.json` of that Headquarter release. Before 1.0.0 there is no compatibility between releases: a ZTNET release bundles exactly one agent release, and moving to a newer agent is a change to this file.

Headquarter has not published a release yet, so the pin is empty and `ztnet setup --hub` stops with "this ZTNET package names no Headquarter agent release yet". Network setup runs first. An empty or invalid agent pin does not prevent setup without `--hub`.

## Building and Checking

| Command | Does |
| --- | --- |
| `scripts/linux-deb.sh <version> <amd64\|arm64> <ztnet-firewalld> <output> [pin]` | Builds `ztnet_<version>_<arch>.deb` with `dpkg-deb` around a release build of the helper (`cargo build --release --target <x86_64\|aarch64>-unknown-linux-musl -p ztnet-device`, static, so one binary serves every Debian and Ubuntu release); file times follow `SOURCE_DATE_EPOCH` (the current commit by default), so it rebuilds byte for byte |
| `scripts/test-linux-package.sh <headquarter-agent.deb> <ztnet-firewalld> [image] [upgrade-fixture.deb]` | Runs `ztnet setup` in Docker (`debian:trixie` by default) with a stand-in `tailscale` package and hub (`scripts/test-linux-hub.py`). Supply a newer agent package to check an upgrade. |

The package check covers installation and removal of the desktop socket and network helper. It checks that ZTNET installs no firewall unit or command and that network-only setup leaves Headquarter out. Setup with `--hub` requires a token, checks the package against the test pin and enrolls the agent as its own user. The check verifies that the agent offers `logs.journal` and `net.tailnet` and that `sample` reports neither as unavailable.

CI builds two Headquarter packages from source for Debian and Ubuntu on `amd64` and Debian on `arm64`. The [install fixture](https://github.com/host39/headquarter/commit/cfca039bc73aa33813011c3d191d52fcdd0bbbee) uses the base agent. The [upgrade fixture](https://github.com/host39/headquarter/commit/c6bdd7a584ed7869b97332897c1f6a50cf848817) enables the Palladium feature and includes live reads and previews. The test hub issues a read-only enrollment. The package check verifies that upgrading preserves the device identity, enrollment, configuration, and Palladium grants. The optional Palladium socket settings stay unset. Compatibility between published packages still needs a release test.

Not covered yet: `ztnet setup` against a real control server and a real hub, and the download from a Headquarter release, which waits for the first one. Releases of the `ztnet` package itself are GitHub Actions builds attached to GitHub releases, like every host39 app.
