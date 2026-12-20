.PHONY: fmt fmt-check lint typecheck test test-integration build scan check hooks

fmt:
	cargo fmt --all

fmt-check:
	cargo fmt --all -- --check

lint:
	cargo clippy --locked --all-targets -- -D warnings

typecheck:
	cargo check --locked --all-targets

test:
	cargo test --locked

test-integration:
	cargo test --locked --test http

build:
	cargo build --locked --release

scan:
	cargo audit
	gitleaks dir . --no-banner

check: fmt-check lint typecheck test test-integration build scan

hooks:
	git config core.hooksPath .githooks
