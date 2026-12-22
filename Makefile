# Root checks for ZTNET. android/ has its own upstream Makefile for building the app.

MARKDOWNLINT := npx --yes markdownlint-cli2@0.25.0
SHELL_SCRIPTS := apps/linux/ztnet apps/linux/packaging/postinst apps/linux/packaging/prerm apps/linux/packaging/postrm scripts/linux-deb.sh scripts/test-linux-package.sh scripts/test-firewall.sh scripts/android-emulator.sh scripts/test-android-firewall.sh scripts/sync-upstream.sh scripts/test-sync-upstream.sh scripts/delete-merged-branch hooks/pre-push scripts/openwrt-tailscaled.sh scripts/openwrt-apk.sh scripts/test-openwrt.sh scripts/test-policy.sh scripts/test-exit-proton.sh scripts/test-trusted.sh scripts/test-backup.sh apps/linux/packaging/90-ztnet-trusted
# Run by BusyBox ash, on the router and in the exit node's Tailscale container.
BUSYBOX_SCRIPTS := apps/exit/exit-node.sh apps/openwrt/files/ztnet apps/openwrt/files/ztnet.init apps/openwrt/files/post-install apps/openwrt/files/post-upgrade apps/openwrt/files/pre-deinstall

.PHONY: help lint lint-markdown lint-shell lint-rust test check

help: ## List the targets
	@grep -E '^[a-z-]+:.*## ' $(MAKEFILE_LIST) | sed 's/:.*## /\t/'

lint: lint-markdown lint-shell lint-rust ## Markdown, shell and Rust checks

lint-markdown: ## markdownlint on the root docs and Claude rules (.markdownlint-cli2.jsonc)
	$(MARKDOWNLINT)

lint-shell: ## shellcheck on the root scripts and hooks
	shellcheck $(SHELL_SCRIPTS)
	shellcheck --shell=busybox $(BUSYBOX_SCRIPTS)

lint-rust: ## rustfmt, Clippy and the rust-imports rule on the Cargo workspace (apps/)
	cargo fmt --all --check
	cargo clippy --workspace --all-targets --all-features -- -D warnings
	@if grep -rnE --include='*.rs' '^[[:space:]]*(pub(\([a-z]+\))?[[:space:]]+)?use[[:space:]]+super::' apps | grep -vE 'use[[:space:]]+super::\*;'; then \
		echo "Use crate:: paths instead of super:: (.claude/rules/rust-imports.md)" >&2; exit 1; fi

test: ## Tests of the Cargo workspace (apps/), the sync script and the trusted network decisions
	cargo test --workspace
	bash scripts/test-sync-upstream.sh
	bash scripts/test-trusted.sh --vectors-only

check: lint test ## Everything that runs outside android/
