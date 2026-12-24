# KYRAX Layer 1 — Multi-Stage Development & Node Container
# NOTE: Phase C/D research prototype image. Not intended for Mainnet or economic value.

FROM rust:1.80-slim-bookworm AS rust-builder

WORKDIR /workspace

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    build-essential \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

RUN cargo build --workspace --release

FROM debian:bookworm-slim AS node-runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -m -u 10001 -s /usr/sbin/nologin kyrax \
    && mkdir -p /data \
    && chown -R kyrax:kyrax /data \
    && chmod 700 /data

WORKDIR /app
COPY --from=rust-builder /workspace/target/release/kyrax-node /usr/local/bin/kyrax-node

VOLUME ["/data"]
USER kyrax

EXPOSE 26656 26657 9100

ENTRYPOINT ["/usr/local/bin/kyrax-node"]
