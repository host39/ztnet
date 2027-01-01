# Backup and Restore

A phone, laptop or desktop saves its whole ZTNET configuration to one file and restores it, on the device alone (#52). There is no account, server or cloud storage in it. Routers use OpenWrt's own backup instead ([openwrt.md](openwrt.md)).

## What the File Holds

| Part | Holds |
| --- | --- |
| `firewall` | Per-application firewall rules. Linux includes confirmed rules, including saved container rules, while Palladium is running |
| `trusted` | Pause At Home, what happens at home, and the trusted networks with their Wi-Fi names and router checks ([trusted-networks.md](trusted-networks.md)) |
| `network` | The control server address, the exit node by its name (`auto:any` for an automatic one), local network access with an exit node, tailnet DNS and accepted routes |

The file holds no key, token, password or sign-in, so it cannot join the network. After a reinstall sign in first, then restore. It is plain JSON that can include app names, allowed sites, Wi-Fi networks and container IDs, so keep it as private as those are. Linux writes it readable by its owner only.

Not in the file: Activity, whether the network is paused or connected right now, the machine's Headquarter agent, upstream settings ZTNET does not offer, and on Android the inherited split tunnelling list.

The standard format is `ztnet-backup` version 1, and the shared cases are in `spec/backup/vectors.json`. A file belongs to one platform, because Linux, Windows and Android name apps differently and macOS has no firewall. An unknown version, field or platform is refused; before 1.0.0 no version is converted.

## Restore

A restore replaces the configuration, all of it or nothing:

1. The whole file is checked first. A damaged or unknown file changes nothing.
2. The changes are shown, and Linux asks before it goes on.
3. If any step fails, the previous configuration comes back.

What this network does not have is skipped and named: an exit node that is gone, or another control server while the device is signed in. A device that is not signed in takes the control server from the file. While the network is paused at home, a restore that changes what is paused is refused; do it after leaving, or after turning Pause At Home off.

## Linux

| Command | Does |
| --- | --- |
| `sudo ztnet backup <file>` | Saves to a new file that belongs to the person who ran `sudo`; an existing file is never overwritten. `-` prints it |
| `sudo ztnet restore --preview <file>` | Compares settings and validates the whole saved policy with Palladium. Use `-` to read standard input |
| `sudo ztnet restore <file>` | Shows the changes, asks, and restores |
| `sudo ztnet restore --yes <file>` | Restores network settings or legacy rules without asking. Required without a terminal or with `-` for standard input |

Back Up and Restore in Settings shows what will change before applying it. Desktop backups and restores include the firewall section only for a member of the Palladium group. [Desktop guide](desktop.md)

With Palladium stopped or absent, the Linux backup omits `firewall` and restore skips that section in a version 1 file. A backup without a firewall section leaves Palladium’s settings alone. For a legacy Palladium firewall change prepared over SSH, use `sudo palladium-firewalld confirm` within 60 seconds to keep it. The other settings stay.

### Restoring versioned Palladium rules

On Linux, **Settings → Restore** shows a read-only preview of version 2 files. Palladium checks access for the signed-in member. Only network and trusted settings go to the ZTNET system service. Switching away from the window clears the preview.

Use `sudo ztnet restore <file>` in a terminal. The network and trusted settings must already match the backup. ZTNET refuses a combined change before importing any rules. You can still restore a network-only backup independently. Desktop restore, `--yes` and standard input cannot approve versioned rule changes.

1. Review the changes, then type `yes`. Palladium can save immediately on a local console.
2. If Palladium starts a trial, check connectivity and type `keep` in the same terminal before the displayed deadline. Press Enter to roll back. Ending the process leaves an unconfirmed trial to expire within 60 seconds.
3. If the reply is lost, ZTNET checks the current saved rules when possible. Check Palladium before trying again. ZTNET never repeats the write automatically.

Linux version 2 files preserve confirmed container rules or version 2 application policy. The current Linux daemon accepts version 1 application policy and **Allow Everything** for live, verified containers. A container name alone cannot identify its current instance. Restore checks the saved ID against live inventory, including for unchanged container rules. Remove an omitted container rule explicitly in Palladium first. Unsupported policies and missing bindings stop the import. The archive never stores live bindings or confirmation credentials.

## Windows

The same commands without `sudo` ([windows.md](windows.md)). The file is a new one with the permissions of its folder.

## macOS

The same commands without `sudo` ([macos.md](macos.md#commands)). The file is a new one that only the member reads, and it holds no app rules.

## Android

Settings has Back Up and Restore. Both use the system's file picker, so the file can be outside the app, and Restore lists what will change before it changes anything. Plain and Headquarter backups mark firewall rules as unavailable. Full preserves its existing rules when they are marked unavailable or omitted. An explicit empty app list in a Full backup clears the rules.

Tests and support can use the existing ADB control path in any variant:

```sh
pkg=io.github.host39.ztnet
adb shell content call --uri content://$pkg.firewall --method backup
adb shell "content call --uri content://$pkg.firewall --method restore-preview --arg '<the backup>'"
adb shell "content call --uri content://$pkg.firewall --method restore --arg '<the backup>'"
```

`restore-preview` changes nothing and returns `current`, `backup` and `skipped`, from which the Restore sheet shows what will change. `restore` returns the same.

## Checks

| Check | Covers |
| --- | --- |
| `cargo test -p ztnet-device`, `go test ./libtailscale/backup` (in `apps/apk/`) | The shared cases, what is skipped, and on Android a restore that fails halfway |
| `sudo scripts/test-backup.sh <ztnet-firewalld> [palladium-firewalld]` (CI) | The Linux commands with stand-ins for the optional Palladium service and tailscaled: a round trip after a wipe, refused files, a restore that fails halfway, skipped settings, no key in the file, and the same through the desktop app's connection. The actual daemon verifies confirmed mixed-policy export, rollback and same-session confirmation with the host firewall switched off. Live container bindings and changes in authorization use a stand-in |
| `scripts/test-android-firewall.sh <apk>` (CI, emulator) | A backup restored after the app was uninstalled and installed again, and refused files |

Traffic enforcement, changes to real container workloads and an exit node on a signed-in phone still need testing on real devices.
