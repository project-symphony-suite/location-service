# Location Service

Rust service scaffold for real-time location ingestion and proximity queries. This scaffold provides only process health, readiness and metrics. Location updates, Redis GEO state, WebSocket feeds and the Matching API are planned work.

## Requirements

- Rust 1.100.1 with `rustfmt` and `clippy` (pinned in `rust-toolchain.toml` and `.tool-versions`)
- Cargo Audit 0.23.0 and Gitleaks 8.30.1 for scans
- Docker for container builds

Install Rust using rustup, then install the pinned scanner with:

```sh
cargo install cargo-audit --version 0.23.0 --locked
```

Install Gitleaks 8.30.1 using your platform package manager.

## Run

```sh
make hooks
HTTP_ADDR=127.0.0.1:8080 cargo run --locked
```

`HTTP_ADDR` defaults to `0.0.0.0:8080` and must resolve to a socket address. `/ready` reports process-only readiness until Redis and other dependencies are connected.

## Endpoints

- `GET /health`: process health
- `GET /ready`: process readiness
- `GET /metrics`: Prometheus text format

Responses include a generated `X-Request-ID`; the service writes structured JSON request logs.

## Quality gates

```sh
make fmt
make fmt-check
make lint
make typecheck
make test
make test-integration
make build
make scan
make check
```

Hooks run local checks. Do not bypass them with `--no-verify`.

## Container

```sh
docker build -t location-service:local .
docker run --rm -p 8080:8080 -e HTTP_ADDR=0.0.0.0:8080 location-service:local
```

## Data and boundaries

The service will own ephemeral driver location and presence state in Redis, with no long-term source-of-truth database initially. Matching will query it through the API; other services must not read its Redis keys directly. No maps or geocoding provider integration is implemented yet.
