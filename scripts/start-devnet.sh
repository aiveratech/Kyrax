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

if ! docker info >/dev/null 2>&1; then
  echo "ERROR: Docker daemon is not running or inaccessible."
  exit 1
fi

echo "Starting kyrax-node-1..4 and kyrax-developer-portal..."
docker compose --profile devnet up --build -d kyrax-node-1 kyrax-node-2 kyrax-node-3 kyrax-node-4 kyrax-portal
docker compose --profile devnet ps

