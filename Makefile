.PHONY: fmt fmt-check lint typecheck test test-integration build scan check hooks

fmt:
	cargo fmt --all

fmt-check:
	cargo fmt --all -- --check

lint:
	cargo clippy --locked --all-targets -- -D warnings
	cargo clippy --locked --lib --bins -- -D warnings -D clippy::panic -D clippy::unwrap_used -D clippy::expect_used -D clippy::indexing_slicing -D clippy::todo -D clippy::unimplemented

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

check: fmt-check lint typecheck test test-integration coverage build scan

.PHONY: coverage
coverage:
	cargo llvm-cov clean --workspace
	cargo llvm-cov --locked --lib --bins --no-report
	REDIS_URL="$${REDIS_URL:-redis://127.0.0.1:6379}" LOCATION_TTL_SECONDS=2 cargo llvm-cov --locked --test http --no-report
	cargo llvm-cov report --fail-under-lines 80

hooks:
	git config core.hooksPath .githooks

.PHONY: scan-image
scan-image:
	docker build --tag location-service:quality .
	@set -eu; archive=$$(mktemp); trap 'rm -f "$$archive"' EXIT; \
	  docker save location-service:quality > "$$archive"; \
	  docker run --rm -v symphony-trivy-db:/root/.cache/trivy -v "$$archive:/image.tar:ro" aquasec/trivy:0.69.3 image --timeout 15m --input /image.tar --scanners vuln --severity HIGH,CRITICAL --exit-code 1
