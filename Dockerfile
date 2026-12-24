# KYRAX Layer 1 — Multi-Stage Development & Node Container
# NOTE: Phase 1 Foundation image. Not intended for Mainnet or economic value.

FROM rust:1.80-slim-bookworm AS rust-builder

WORKDIR /workspace

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    libssl-dev \
    build-essential \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

COPY Cargo.toml ./
COPY crates ./crates

# Build workspace (requires Cargo.lock generated on first toolchain build)
RUN cargo build --workspace --release

FROM debian:bookworm-slim AS node-runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -m -u 10001 -s /usr/sbin/nologin kyrax

WORKDIR /app
COPY --from=rust-builder /workspace/target/release/kyrax-node /usr/local/bin/kyrax-node

USER kyrax

EXPOSE 26656 26657

ENTRYPOINT ["/usr/local/bin/kyrax-node"]
