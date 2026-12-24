#!/usr/bin/env bash
set -euo pipefail

echo "KYRAX Local Devnet Starter (4-Validator BFT Topology)"

if ! command -v docker >/dev/null 2>&1; then
  echo "ERROR: Docker not found. Install Docker Engine + Compose v2 to launch multi-node devnet containers."
  exit 1
fi

if ! docker compose version >/dev/null 2>&1; then
  echo "ERROR: Docker Compose v2 plugin not available."
  exit 1
fi

echo "Starting kyrax-val-1..4 and kyrax-developer-portal..."
docker compose --profile devnet up --build -d
docker compose ps
