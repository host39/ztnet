# Root checks for ZTNET. android/ has its own upstream Makefile for building the app.

.PHONY: help test audit check

.DEFAULT_GOAL := help

MARKDOWNLINT := npx --yes markdownlint-cli2@0.25.0

help:
	@echo "Targets:"
	@echo "  test   Cargo workspace tests (apps/), the upstream sync and the trusted network decisions"
	@echo "  audit  Dependency advisories, licenses, and sources (needs cargo-deny and the network)"
	@echo "  check  Format, lint, and test everything outside android/"

test:
	cargo test --workspace
	bash scripts/test-sync-upstream.sh
	bash scripts/test-trusted.sh --vectors-only

# The Security workflow runs the same checks; `deny.toml` holds the rules.
audit:
	@command -v cargo-deny >/dev/null || (echo "Install cargo-deny first: cargo install --locked cargo-deny" && false)
	cargo deny --all-features check

check:
	cargo fmt --all
	$(MARKDOWNLINT) --fix
	bash scripts/lint-shell.sh
	cargo clippy --workspace --all-targets --all-features -- -D warnings
	bash scripts/lint-rust-imports.sh
	$(MAKE) --no-print-directory test
