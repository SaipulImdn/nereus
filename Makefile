# Developer shortcuts. Each target is a thin wrapper around cargo, so CI and
# local runs execute the same commands.

TARGETS := x86_64-apple-darwin aarch64-apple-darwin

.PHONY: help fmt fmt-check lint test check build release audit ci clean

help: ## Show available targets
	@grep -E '^[a-z-]+:.*## ' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  %-10s %s\n", $$1, $$2}'

fmt: ## Format all code
	cargo fmt --all

fmt-check: ## Check formatting
	cargo fmt --all -- --check

lint: ## Run Clippy with warnings as errors
	cargo clippy --workspace --all-targets --locked -- -D warnings

test: ## Run all tests
	cargo test --workspace --locked

check: ## Type-check the workspace
	cargo check --workspace --all-targets --locked

build: ## Build a debug binary for the host
	cargo build --locked

release: ## Build release binaries for Intel and Apple Silicon
	@for target in $(TARGETS); do \
		cargo build --release --locked --target $$target || exit 1; \
	done

audit: ## Audit dependencies for known vulnerabilities (needs cargo-audit)
	cargo audit --deny warnings

ci: fmt-check lint check test ## Run the same checks as CI

clean: ## Remove build artifacts
	cargo clean
