# Root checks for ZTNET. android/ has its own upstream Makefile for building the app.

MARKDOWNLINT := npx --yes markdownlint-cli2@0.25.0
SHELL_SCRIPTS := scripts/sync-upstream.sh scripts/delete-merged-branch hooks/pre-push

.PHONY: help lint lint-markdown lint-shell check

help: ## List the targets
	@grep -E '^[a-z-]+:.*## ' $(MAKEFILE_LIST) | sed 's/:.*## /\t/'

lint: lint-markdown lint-shell ## Markdown and shell checks

lint-markdown: ## markdownlint on the root docs and Claude rules (.markdownlint-cli2.jsonc)
	$(MARKDOWNLINT)

lint-shell: ## shellcheck on the root scripts and hooks
	shellcheck $(SHELL_SCRIPTS)

check: lint ## Everything that runs outside android/
