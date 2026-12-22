#!/usr/bin/env bash
# Runs ShellCheck on the root scripts and hooks. apps/apk/ keeps upstream's own tooling.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

shellcheck apps/linux/ztnet apps/linux/packaging/{postinst,prerm,postrm,90-ztnet-trusted} \
  scripts/*.sh scripts/delete-merged-branch hooks/pre-push
# Run by BusyBox ash, on the router and in the exit node's Tailscale container.
shellcheck --shell=busybox apps/exit/exit-node.sh \
  apps/openwrt/files/{ztnet,ztnet.init,post-install,post-upgrade,pre-deinstall}
