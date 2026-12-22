# Root checks for ZTNET. android/ has its own upstream Makefile for building the app.

.PHONY: help test audit check desktop

.DEFAULT_GOAL := help

MARKDOWNLINT := npx --yes markdownlint-cli2@0.25.0

help:
	@echo "Targets:"
	@echo "  test   Cargo workspace tests (apps/), the upstream sync and the trusted network decisions"
	@echo "  audit  Dependency advisories, licenses, and sources (needs cargo-deny and the network)"
	@echo "  desktop  Checks of the Linux desktop app (needs pnpm and WebKitGTK, docs/desktop.md)"
	@echo "  check  Format, lint, and test everything outside android/"

test:
	cargo test --workspace
	bash scripts/test-sync-upstream.sh
	bash scripts/test-trusted.sh --vectors-only

# The Security workflow runs the same checks; `deny.toml` holds the rules.
audit:
	@command -v cargo-deny >/dev/null || (echo "Install cargo-deny first: cargo install --locked cargo-deny" && false)
	cargo deny --all-features check
	cargo deny --manifest-path apps/desktop/shell/Cargo.toml --all-features check

# Apart from `check`: only the desktop app needs Node.js packages and WebKitGTK. The shell embeds
# the built page, so the page is built first.
desktop:
	cd apps/desktop && pnpm check && pnpm test && pnpm build
	cd apps/desktop/shell && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test

check:
	cargo fmt --all
	$(MARKDOWNLINT) --fix
	bash scripts/lint-shell.sh
	cargo clippy --workspace --all-targets --all-features -- -D warnings
	bash scripts/lint-rust-imports.sh
	$(MAKE) --no-print-directory test
