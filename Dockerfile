# Multi-stage Dockerfile for RustCast (Rust Core + Liquidsoap 2.x)
FROM rust:1-bookworm AS builder

WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY assets ./assets
COPY crates ./crates

RUN cargo build --release -p rustcast-server

FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    curl \
    ffmpeg \
    fonts-dejavu-core \
    liquidsoap \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -m -u 1000 rustcast

WORKDIR /app
COPY --from=builder /app/target/release/rustcast-server /usr/local/bin/rustcast-server
COPY assets ./assets

RUN mkdir -p /app/media /app/data && chown -R rustcast:rustcast /app
USER rustcast

ENV RUSTCAST_BIND=0.0.0.0:8000 \
    RUSTCAST_DATA_DIR=/app/data/stations \
    RUSTCAST_MEDIA_DIR=/app/media/rustcast \
    RUSTCAST_AUDIO_ENGINE=liquidsoap \
    RUST_LOG=info

EXPOSE 8000 8005 1935

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -fsS http://127.0.0.1:8000/health || exit 1

ENTRYPOINT ["/usr/local/bin/rustcast-server"]
