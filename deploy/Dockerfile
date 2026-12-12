# Stage 1: Build Flutter Web unified frontend (base-href=/)
FROM ghcr.io/cirruslabs/flutter:3.29.0 AS flutter-builder
WORKDIR /src/app
COPY app/pubspec.yaml app/pubspec.lock ./
RUN flutter pub get
COPY app/ ./
RUN flutter build web --release --base-href /

# Stage 2: Build pure-Rust standalone sod-server binary
FROM rust:1.85-bookworm AS rust-builder
WORKDIR /src/rust
COPY rust/ ./
RUN cargo build --release --bin sod-server

# Stage 3: Minimal runtime image
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl ffmpeg && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=rust-builder /src/rust/target/release/sod-server /app/sod-server
COPY --from=flutter-builder /src/app/build/web /app/web

ENV SOD_DATA_DIR=/data \
    SOD_BIND_ADDR=0.0.0.0 \
    SOD_HTTP_PORT=18080 \
    SOD_HTTPS_PORT=18443 \
    SOD_REALTIME_PORT=18444 \
    SOD_DNS_PORT=5353 \
    SOD_WEB_DIR=/app/web

VOLUME ["/data"]
EXPOSE 18080 18443 18444 5353/udp

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD curl -fsS http://127.0.0.1:18080/_sod/status || exit 1

ENTRYPOINT ["/app/sod-server", "serve"]
