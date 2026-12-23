#!/usr/bin/env bash
# Builds the macOS disk image (docs/macos.md): the desktop app with the `ztnet` command inside,
# for Apple silicon. Needs a Mac with Xcode's command line tools, Rust, Node.js and pnpm. No
# developer account: the signature is an ad-hoc one, which names nobody.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

target=aarch64-apple-darwin
rustup target add "$target"
# As in the bundle, whose oldest macOS is in apps/dmg/tauri.conf.json.
export MACOSX_DEPLOYMENT_TARGET=15.0
cargo build --locked --release -p ztnet-firewall --target "$target"
ztnet=target/$target/release/ztnet
cp "$ztnet-firewalld" "$ztnet"
# Tauri signs the app around it, but not a program it only copies.
codesign --force --sign - "$ztnet"

cd apps/dap
pnpm install --frozen-lockfile
pnpm tauri build --target "$target" --config ../dmg/tauri.conf.json
