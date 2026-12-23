# Builds the Windows installer (docs/windows.md): the desktop app and ZTNET's service, which is
# also the `ztnet` command. Needs Rust, Node.js and pnpm; not signed.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

Push-Location (Join-Path $PSScriptRoot '..')
try {
  cargo build --locked --release -p ztnet-firewall
  Set-Location apps/dap
  pnpm install --frozen-lockfile
  pnpm tauri build --config ../exe/tauri.conf.json
} finally {
  Pop-Location
}
