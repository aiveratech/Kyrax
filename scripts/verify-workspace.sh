#!/usr/bin/env bash
set -euo pipefail

echo "KYRAX Workspace Verification Script"
if command -v cargo >/dev/null 2>&1; then
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
else
  echo "WARNING: cargo not found in this environment. Run Rust checks in CI or local Rust 1.80+."
fi

if command -v npm >/dev/null 2>&1; then
  npm run lint
  npm run build
fi
