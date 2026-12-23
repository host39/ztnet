#!/usr/bin/env bash
# Builds the macOS disk image (docs/macos.md): the desktop app with the `ztnet` command inside.
# Needs a Mac with Xcode's command line tools, Rust, Node.js and pnpm. No developer account: the
# signature is an ad-hoc one, which names nobody.
#
#   scripts/macos-dmg.sh [universal]
#
# For Apple silicon, or with `universal` for Intel too. CI adds Intel only while the
# repository variable INTEL_MACS is `true`.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

case "${1-}" in
  "") bundle=aarch64-apple-darwin targets=(aarch64-apple-darwin) ;;
  universal) bundle=universal-apple-darwin targets=(aarch64-apple-darwin x86_64-apple-darwin) ;;
  *)
    echo "Usage: $0 [universal]" >&2
    exit 2
    ;;
esac
rustup target add "${targets[@]}"
# As in the bundle, whose oldest macOS is in apps/dmg/tauri.conf.json.
export MACOSX_DEPLOYMENT_TARGET=15.0
programs=()
for target in "${targets[@]}"; do
  cargo build --locked --release -p ztnet-firewall --target "$target"
  programs+=("target/$target/release/ztnet-firewalld")
done
mkdir -p target/macos
lipo -create -output target/macos/ztnet "${programs[@]}"
# Tauri signs the app around it, but not a program it only copies.
codesign --force --sign - target/macos/ztnet

cd apps/dap
pnpm install --frozen-lockfile
pnpm tauri build --target "$bundle" --config ../dmg/tauri.conf.json
