#!/usr/bin/env bash
# Builds the macOS disk image (docs/macos.md): the desktop app with the `ztnet` command inside,
# for Apple silicon and Intel in one file. Needs a Mac with Xcode's command line tools, Rust,
# Node.js and pnpm. No developer account: the signature is an ad-hoc one, which names nobody.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

targets=(aarch64-apple-darwin x86_64-apple-darwin)
universal=target/universal-apple-darwin
rustup target add "${targets[@]}"
# As in the bundle, whose oldest macOS is in apps/dmg/tauri.conf.json.
export MACOSX_DEPLOYMENT_TARGET=15.0
for target in "${targets[@]}"; do
  cargo build --locked --release -p ztnet-firewall --target "$target"
done
mkdir -p "$universal"
lipo -create -output "$universal/ztnet" target/{aarch64,x86_64}-apple-darwin/release/ztnet-firewalld
# Tauri signs the app around it, but not a program it only copies.
codesign --force --sign - "$universal/ztnet"

cd apps/dap
pnpm install --frozen-lockfile
pnpm tauri build --target universal-apple-darwin --config ../dmg/tauri.conf.json
