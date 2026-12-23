FROM rust:1.100.1-alpine AS build
RUN apk add --no-cache build-base
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --locked --release

FROM gcr.io/distroless/static-debian12:nonroot
COPY --from=build /app/target/release/location-service /location-service
USER nonroot:nonroot
EXPOSE 8080
ENTRYPOINT ["/location-service"]
