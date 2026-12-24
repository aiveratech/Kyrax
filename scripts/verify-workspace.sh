#!/usr/bin/env bash
set -euo pipefail

echo "KYRAX Workspace & Local Devnet Verification Script"
echo "Consensus status: RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE"

if command -v cargo >/dev/null 2>&1; then
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets --all-features -- -D warnings
  cargo test --workspace --all-features
  cargo build --workspace --release
else
  echo "WARNING: cargo not found in this environment. Run Rust checks in CI or local Rust 1.80+."
fi

if command -v npm >/dev/null 2>&1; then
  npm run lint
  npm run build
fi

if command -v docker >/dev/null 2>&1 && docker compose version >/dev/null 2>&1; then
  docker compose --profile devnet config -q
  echo "Docker Compose devnet config syntax verified."
else
  echo "INFO: Docker / Docker Compose v2 not installed; skipping container validation."
fi

if command -v cargo-fuzz >/dev/null 2>&1; then
  echo "cargo-fuzz detected; run nightly fuzz targets manually from ./fuzz."
else
  echo "INFO: cargo-fuzz not installed; skipping libFuzzer runs."
fi
