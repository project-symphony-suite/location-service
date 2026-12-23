# Location Service

Rust service for real-time location ingestion and proximity queries. With `REDIS_URL`, updates use Redis GEO plus expiring presence payloads; GEO members with expired presence are removed during nearby queries. Without Redis configured, isolated development can use in-memory state. WebSocket streaming remains Phase 8.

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

`HTTP_ADDR` defaults to `0.0.0.0:8080` and must resolve to a socket address. Set `REDIS_URL` to use Redis. `LOCATION_TTL_SECONDS` defaults to 120 and accepts 1–86400 seconds. `/ready` pings Redis when configured and returns 503 when it is unavailable.

## Endpoints

- `GET /health`: process health
- `GET /ready`: service and configured Redis readiness
- `GET /metrics`: Prometheus text format
- `POST /v1/location/update`: JSON `{ "driverId", "lat", "lng", "updatedAt" }`; coordinates are range checked and the server sets the update time.
- `GET /v1/location/nearby?lat=...&lng=...&radiusKm=...`: returns fresh locations within 0–100 km, ordered by distance.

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

The service owns ephemeral driver location and presence state in Redis, with no long-term source-of-truth database initially. Redis keys use the `ps:location:` prefix. Matching will query it through the API; other services must not read its Redis keys directly. No maps or geocoding provider integration is implemented yet.

## Pull request quality

The **Required quality** job runs on pull requests and merge queue updates. It starts a disposable Redis instance. Reproduce the checks with that dependency running:

```sh
make check
gitleaks git --redact --no-banner .
make scan-image
```

Use a full Git checkout for history scanning. Docker pulls Trivy 0.69.3 automatically. Trivy caches its vulnerability database in the local Docker volume `symphony-trivy-db` and has a 15-minute timeout. The image scan rejects high and critical vulnerabilities, including those without a fix. A failed tool installation, unavailable database, or failed scan blocks the job.

The runtime image uses a statically linked musl binary. The Alpine builder provides compilation tools, while the distroless static image runs the binary as a non-root user without a dynamic glibc or OpenSSL dependency.

## Runtime safety checks

Install `rustup component add llvm-tools-preview` and `cargo install cargo-llvm-cov --version 0.9.4 --locked`. Run `make check` with Redis available. Production Clippy rejects panic, unwrap, expect, indexing, todo and unimplemented. Unsafe code is forbidden and release arithmetic checks overflow. Unit and Redis tests must jointly cover 80% of lines. LLVM branch instrumentation is unstable on this Rust toolchain.
