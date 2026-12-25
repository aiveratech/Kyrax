#!/usr/bin/env bash
set -euo pipefail

# Non-Docker Linux local devnet launcher for 4 independent KYRAX OS node processes:
#   kyrax-node-1 .. kyrax-node-4
# Each node receives its own data directory, 0o600 validator & P2P keys, SigningWatermark,
# P2P TCP port, RPC port, and Prometheus metrics port. No secret keys are hardcoded.
# Usage:
#   ./scripts/start-local-devnet.sh start
#   ./scripts/start-local-devnet.sh status
#   ./scripts/start-local-devnet.sh stop
#   ./scripts/start-local-devnet.sh --smoke-test

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RUNTIME_DIR="${KYRAX_LOCAL_DEVNET_DIR:-${ROOT_DIR}/.local-devnet}"
BIN_PATH="${KYRAX_NODE_BIN:-${ROOT_DIR}/target/release/kyrax-node}"
CHAIN_ID="${KYRAX_CHAIN_ID:-kyrax-local-devnet-0}"
CMD="${1:-start}"

if [[ " ${PATH} " != *"${HOME}/.cargo/bin"* ]] && [[ -d "${HOME}/.cargo/bin" ]]; then
  export PATH="${HOME}/.cargo/bin:${PATH}"
fi

P2P_PORTS=(26656 26666 26676 26686)
RPC_PORTS=(26657 26667 26677 26687)
METRICS_PORTS=(9101 9102 9103 9104)
NODE_IDS=(kyrax-node-1 kyrax-node-2 kyrax-node-3 kyrax-node-4)

stop_nodes() {
  if [[ ! -d "${RUNTIME_DIR}" ]]; then
    return 0
  fi
  for i in 0 1 2 3; do
    local pid_file="${RUNTIME_DIR}/node-$((i+1)).pid"
    if [[ -f "${pid_file}" ]]; then
      local pid
      pid="$(cat "${pid_file}" || true)"
      if [[ -n "${pid}" ]] && kill -0 "${pid}" 2>/dev/null; then
        kill "${pid}" 2>/dev/null || true
        wait "${pid}" 2>/dev/null || true
      fi
      rm -f "${pid_file}"
    fi
  done
}

show_status() {
  for i in 0 1 2 3; do
    local rpc="127.0.0.1:${RPC_PORTS[$i]}"
    local met="127.0.0.1:${METRICS_PORTS[$i]}"
    echo "=== ${NODE_IDS[$i]} (RPC ${rpc}, Metrics ${met}) ==="
    curl -fsS "http://${rpc}/health" || echo "DISCONNECTED"
    echo ""
  done
}

start_nodes() {
  local max_height="${1:-}"
  stop_nodes

  if [[ ! -x "${BIN_PATH}" ]]; then
    echo "Building kyrax-node release binary..."
    (cd "${ROOT_DIR}" && cargo build --release -p kyrax-node)
  fi

  mkdir -p "${RUNTIME_DIR}/identities" "${RUNTIME_DIR}/logs"

  for i in 0 1 2 3; do
    local idx=$((i+1))
    local nid="${NODE_IDS[$i]}"
    local ddir="${RUNTIME_DIR}/${nid}"
    mkdir -p "${ddir}"
    chmod 700 "${ddir}"

    KYRAX_NODE_ID="${nid}" \
    KYRAX_NETWORK="local-devnet" \
    KYRAX_CHAIN_ID="${CHAIN_ID}" \
    KYRAX_VALIDATOR_MODE="persistent-devnet" \
    KYRAX_DATA_DIR="${ddir}" \
    KYRAX_KEY_FILE="${ddir}/validator.key" \
    KYRAX_P2P_BIND="127.0.0.1:${P2P_PORTS[$i]}" \
    KYRAX_RPC_BIND="127.0.0.1:${RPC_PORTS[$i]}" \
      "${BIN_PATH}" --init-keys-only > "${RUNTIME_DIR}/identities/${nid}.json"
  done

  local block_time_ms="${KYRAX_TARGET_BLOCK_TIME_MS:-${KYRAX_BLOCK_INTERVAL_MS:-400}}"
  if ! [[ "${block_time_ms}" =~ ^[0-9]+$ ]] || [ "${block_time_ms}" -lt 250 ]; then
    echo "ERROR: target_block_time_ms must be an integer >= 250, got '${block_time_ms}'" >&2
    exit 1
  fi

  node -e "
    const fs = require('fs');
    const dir = process.argv[1];
    const chainId = process.argv[2];
    const targetBlockTimeMs = Number(process.argv[3]);
    const ids = ['kyrax-node-1','kyrax-node-2','kyrax-node-3','kyrax-node-4'];
    const validators = ids.map(id => {
      const s = JSON.parse(fs.readFileSync(dir + '/identities/' + id + '.json', 'utf8'));
      return { id: s.node_id, address: s.validator_address, voting_power: 100 };
    });
    fs.writeFileSync(dir + '/genesis.json', JSON.stringify({ chain_id: chainId, target_block_time_ms: targetBlockTimeMs, validators }, null, 2));
  " "${RUNTIME_DIR}" "${CHAIN_ID}" "${block_time_ms}"

  for i in 0 1 2 3; do
    local idx=$((i+1))
    local nid="${NODE_IDS[$i]}"
    local ddir="${RUNTIME_DIR}/${nid}"
    local boot=""
    if [[ $i -gt 0 ]]; then
      boot="127.0.0.1:${P2P_PORTS[$((i-1))]}"
    fi
    local extra_env=()
    if [[ -n "${max_height}" ]]; then
      extra_env+=("KYRAX_MAX_HEIGHT=${max_height}")
    fi

    env \
      KYRAX_NODE_ID="${nid}" \
      KYRAX_NETWORK="local-devnet" \
      KYRAX_CHAIN_ID="${CHAIN_ID}" \
      KYRAX_VALIDATOR_MODE="persistent-devnet" \
      KYRAX_DATA_DIR="${ddir}" \
      KYRAX_KEY_FILE="${ddir}/validator.key" \
      KYRAX_P2P_BIND="127.0.0.1:${P2P_PORTS[$i]}" \
      KYRAX_RPC_BIND="127.0.0.1:${RPC_PORTS[$i]}" \
      KYRAX_METRICS_BIND="127.0.0.1:${METRICS_PORTS[$i]}" \
      KYRAX_SERVE_METRICS="1" \
      KYRAX_BOOTSTRAP_PEERS="${boot}" \
      KYRAX_GENESIS_FILE="${RUNTIME_DIR}/genesis.json" \
      KYRAX_BLOCK_INTERVAL_MS="${block_time_ms}" \
      KYRAX_ROUND_TIMEOUT_MS="1500" \
      KYRAX_LOG_LEVEL="info" \
      "${extra_env[@]}" \
      "${BIN_PATH}" > "${RUNTIME_DIR}/logs/${nid}.log" 2>&1 &

    echo $! > "${RUNTIME_DIR}/node-${idx}.pid"
  done

  echo "Started 4 KYRAX OS processes (kyrax-node-1..4) without Docker."
  echo "Logs: ${RUNTIME_DIR}/logs/"
}

smoke_test() {
  trap stop_nodes EXIT
  start_nodes "8"

  for _ in $(seq 1 40); do
    if node -e "
      const http = require('http');
      const ports = [26657, 26667, 26677, 26687];
      Promise.all(ports.map(p => new Promise((res, rej) => {
        http.get('http://127.0.0.1:' + p + '/status', r => {
          let b = ''; r.on('data', d => b += d); r.on('end', () => {
            try { res(JSON.parse(b)); } catch (e) { rej(e); }
          });
        }).on('error', rej);
      }))).then(sts => {
        const ready = sts.every(s => s.connected_peers === 3 && s.finalized_height >= 2);
        if (!ready) process.exit(1);
        Promise.all(ports.map(p => new Promise((res, rej) => {
          http.get('http://127.0.0.1:' + p + '/api/v1/blocks/2', r => {
            let b = ''; r.on('data', d => b += d); r.on('end', () => res(JSON.parse(b)));
          }).on('error', rej);
        }))).then(blks => {
          const hashes = new Set(blks.map(b => b.block_hash));
          if (hashes.size !== 1) process.exit(2);
          console.log('LOCAL_LINUX_4NODE_CONVERGED_H2_HASH=' + blks[0].block_hash);
          sts.forEach(s => console.log(s.node_id + ' peers=' + s.connected_peers + ' finalized=' + s.finalized_height + ' hash=' + s.latest_finalized_hash));
        });
      }).catch(() => process.exit(1));
    " 2>/dev/null; then
      show_status
      echo "Smoke test passed cleanly; stopping temporary local devnet processes."
      return 0
    fi
    sleep 0.4
  done

  echo "ERROR: Local 4-node devnet did not converge in time."
  tail -n 30 "${RUNTIME_DIR}"/logs/*.log || true
  return 1
}

case "${CMD}" in
  start)
    start_nodes
    ;;
  status)
    show_status
    ;;
  stop)
    stop_nodes
    echo "Stopped KYRAX local devnet processes."
    ;;
  --smoke-test|smoke-test)
    smoke_test
    ;;
  *)
    echo "Usage: $0 {start|status|stop|--smoke-test}"
    exit 1
    ;;
esac
