# Location Service

Rust service for real-time location ingestion and proximity queries. Phase 3 provides validated location updates and nearby-driver queries over in-memory state using a Haversine distance calculation. Redis GEO persistence is Phase 4; WebSocket streaming is Phase 8. Data is lost on restart.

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
- `POST /v1/location/update`: JSON `{ "driverId", "lat", "lng", "updatedAt" }`; coordinates are range checked and the server sets the update time.
- `GET /v1/location/nearby?lat=...&lng=...&radiusKm=...`: returns in-memory locations within 0–100 km, ordered by distance.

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
