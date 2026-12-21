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
	cargo test --locked --lib --bins

test-integration:
	REDIS_URL="$${REDIS_URL:-redis://127.0.0.1:6379}" LOCATION_TTL_SECONDS=2 cargo test --locked --test http

build:
	cargo build --locked --release

scan:
	cargo audit
	gitleaks dir . --no-banner

check: fmt-check lint typecheck test test-integration build scan

hooks:
	git config core.hooksPath .githooks
