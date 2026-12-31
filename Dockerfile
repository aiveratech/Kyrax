# KYRAX Layer 1 — Multi-Stage Development & Node Container
# NOTE: Phase C/D research prototype image. Not intended for Mainnet or economic value.

FROM rust:1.85.0-slim-bookworm AS rust-builder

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
    curl \
    jq \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -m -u 10001 -s /usr/sbin/nologin kyrax \
    && mkdir -p /data /shared \
    && chown -R kyrax:kyrax /data /shared \
    && chmod 700 /data

WORKDIR /app
COPY --from=rust-builder /workspace/target/release/kyrax-node /usr/local/bin/kyrax-node
COPY docker/devnet-entrypoint.sh /usr/local/bin/devnet-entrypoint.sh
RUN chmod +x /usr/local/bin/devnet-entrypoint.sh

VOLUME ["/data"]
USER kyrax

EXPOSE 26656 26657 9100

HEALTHCHECK --interval=5s --timeout=3s --retries=12 CMD curl -fsS http://127.0.0.1:26657/health >/dev/null || exit 1

ENTRYPOINT ["/usr/local/bin/devnet-entrypoint.sh"]

