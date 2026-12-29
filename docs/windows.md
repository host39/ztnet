# ZTNET on Windows

One installer brings the member's window and tray menu, the per-app firewall and the `ztnet` command (#34). Why it works this way: [ADR-009](adr/009-windows-app-and-firewall.md). It needs 64-bit Windows 10 or 11 on an Intel or AMD processor.

## Install

1. For the network, install the official [Tailscale app](https://tailscale.com/download/windows). The firewall alone does not need it.
2. Run the ZTNET setup file as an administrator. Windows SmartScreen warns first, because the file is not signed: choose More Info, then Run Anyway.
3. Open ZTNET from the Start menu and join a network, or go straight to Firewall.

Running a newer setup file updates ZTNET. The rules stay in force meanwhile, also when the setup uninstalls the old version first. When you cancel it there, the desktop app is gone but the rules still hold and `ztnet` still works: run a setup again, then uninstall if you want ZTNET gone. Uninstall ZTNET in Windows Settings: the service and every filter go. The rules stay in `C:\ProgramData\ZTNET` unless Delete The Application Data is ticked.

## What Differs From Linux

The pages are those of the [desktop app](desktop.md).

| On Linux | On Windows |
| --- | --- |
| An app is a `.desktop` name or a path | An app is a program's full path or a Store app's package family name |
| Skip Exit Node | Not possible without a signed driver. The app hides it and `--skip-exit` is refused |
| Members are in the `ztnet` group | Everyone signed in at the computer may manage it |
| A program in a terminal shares the terminal's rule | Every program has its own rule, however it was started |
| `ztnet firewall run` | Not needed |
| A site opens with the DNS answer | The first connection to a new subdomain may fail; the next one works |

## Apps That Use WebView2

Many apps (Widgets, Teams, Office and Outlook among them) show web pages with Microsoft Edge WebView2. Its program, `msedgewebview2.exe`, lies outside the app's folder and makes those connections itself, so **a rule for such an app does not stop its web pages**, also when the window shows the app as blocked.

The list of apps has Microsoft Edge WebView2 as a program of its own. Its rule holds for every app that uses it and follows its updates. Telling those apps apart would take a signed driver.

The window says this for a program that brings `WebView2Loader.dll`. It cannot look into the folder of a Store app, so there it says it for every one that has a rule.

## New Versions of an App

A rule for a program in a version folder covers every version and moves to the newest within a second. Two rules that turn out to be one app, from a backup for example, become the stricter one. A Store app's new package is picked up within 15 seconds, and runs without its rule until then.

A restore from Remote Desktop waits for Keep The Change on the Firewall page, like every change from there.

## Commands

`C:\Program Files\ZTNET\ztnet.exe` has the commands of the Linux one, without `sudo`:

| Command | Guide |
| --- | --- |
| `ztnet firewall ...` | [firewall.md](https://github.com/host39/ztnet/blob/c92b9b99c9b1153860bb0be5360c5bc5fae94544/docs/firewall.md#rules) |
| `ztnet trusted ...` | [trusted-networks.md](trusted-networks.md#linux) |
| `ztnet up`, `ztnet down` | The on/off switch |
| `ztnet backup`, `ztnet restore` | [backup.md](backup.md#linux) |

```powershell
& "C:\Program Files\ZTNET\ztnet.exe" firewall block "C:\Program Files\Example\example.exe"
```

From Remote Desktop, SSH or a scheduled task a change of rules is undone after 60 seconds unless `ztnet firewall confirm` follows.

## How It Works

`ztnet.exe` also runs as the Windows service `ZTNET`. The rules are its filters in the Windows Filtering Platform, which hold while the service is stopped, after a crash and from the start of Windows. Names of listed sites open only while the service runs.

The local network that stays open is the subnets of the addresses on hardware network adapters, none wider than `/8` for IPv4 or `/48` for IPv6. Routes of a VPN or another virtual adapter do not count, and neither does an address on a Hyper-V switch, a network bridge, a team or a VLAN adapter.

| What | Where |
| --- | --- |
| Rules, trusted networks, Activity, the service's log | `C:\ProgramData\ZTNET`, for administrators only |
| Requests about the firewall and the network | The pipes `\\.\pipe\ProtectedPrefix\Administrators\ZTNET\firewall` and `...\network`, with the requests of [firewall.md](https://github.com/host39/ztnet/blob/c92b9b99c9b1153860bb0be5360c5bc5fae94544/docs/firewall.md#local-api) and [desktop.md](desktop.md#how-it-works) |
| The filters, to look at | `netsh wfp show filters`, names starting with `ZTNET:` |

The log holds the service's own errors, never traffic ([ADR-004](adr/004-no-traffic-logs.md)). Trusted networks are checked when Windows reports a change of addresses. Tailscale lets only the person who joined the network disconnect it, so ZTNET pauses by itself only while that person is signed in to Windows; it tries again every minute until then.

## Working on It

| Path | What it is |
| --- | --- |
| `apps/exe/` | The installer: Tauri's NSIS settings and the hooks for the service |
| `apps/dca/` | The window, shared with Linux |
| `apps/device/src/windows/`, `apps/device/src/plan.rs` | The service, and what the filters are |
| `packages/windows/` | The calls into Windows, the one crate with unsafe code |

On Windows with Rust, Node.js and pnpm (`pnpm install` in `apps/dca`):

| Command | Does |
| --- | --- |
| `pwsh scripts/windows-exe.ps1` | Builds the installer |
| `pwsh scripts/test-windows.ps1 <setup.exe> <headscale.exe> [folder]` | Installs it and checks it with real connections. It changes the computer, so only on a throwaway one |

CI's Windows job runs both on `windows-latest` and keeps the installer and a screenshot as `ztnet-windows`. It is off until shortly before the release and runs while the repository variable `ENABLE_EXE` is `true`. `cargo test -p ztnet-device` checks the filters against the shared vectors on every system.

Not covered yet, for the owner on a real computer: a restart of Windows with rules, the desktop of Windows 10 and 11 with the tray, start on login, Remote Desktop, a Store app's rule with traffic, Wi-Fi names, an exit node, and a hosted Tailscale sign-in in the browser.
