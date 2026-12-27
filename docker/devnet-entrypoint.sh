#!/usr/bin/env bash
set -euo pipefail

# Non-secret container entrypoint for KYRAX 4-validator local Docker devnet.
# Secret keys (`validator.key`, `p2p_static.key`) are created solely inside each
# container's private `/data` volume with 0o600 permissions. Only non-secret public
# addresses are exchanged via `/shared/identities/*.json` to assemble genesis.json.

SHARED_DIR="${KYRAX_SHARED_DIR:-/shared}"
IDENT_DIR="${SHARED_DIR}/identities"
GENESIS_PATH="${KYRAX_GENESIS_FILE:-${SHARED_DIR}/genesis.json}"
CHAIN_ID="${KYRAX_CHAIN_ID:-kyrax-local-devnet-0}"
NODE_ID="${KYRAX_NODE_ID:-kyrax-node-1}"
EXPECTED_VALIDATORS="${KYRAX_EXPECTED_VALIDATORS:-kyrax-node-1 kyrax-node-2 kyrax-node-3 kyrax-node-4}"

mkdir -p "${IDENT_DIR}"

SUMMARY_JSON="$(/usr/local/bin/kyrax-node --init-keys-only)"
TMP_ID="${IDENT_DIR}/.${NODE_ID}.json.tmp.$$"
printf '%s\n' "${SUMMARY_JSON}" > "${TMP_ID}"
mv -f "${TMP_ID}" "${IDENT_DIR}/${NODE_ID}.json"

if [ "${KYRAX_AUTO_GENESIS:-1}" = "1" ] && [ ! -f "${GENESIS_PATH}" ]; then
  echo "[${NODE_ID}] Waiting for non-secret validator public identities in ${IDENT_DIR}..."
  for _ in $(seq 1 120); do
    READY=1
    for vid in ${EXPECTED_VALIDATORS}; do
      if [ ! -s "${IDENT_DIR}/${vid}.json" ]; then
        READY=0
        break
      fi
    done
    if [ "${READY}" = "1" ]; then
      break
    fi
    sleep 0.5
  done

  IDENT_FILES=()
  for vid in ${EXPECTED_VALIDATORS}; do
    ID_FILE="${IDENT_DIR}/${vid}.json"
    if [ ! -s "${ID_FILE}" ]; then
      echo "[${NODE_ID}] ERROR: missing validator public identity file ${ID_FILE}" >&2
      exit 1
    fi
    IDENT_FILES+=("${ID_FILE}")
  done

  read -r FIRST_VALIDATOR _ <<< "${EXPECTED_VALIDATORS}"
  if [ "${NODE_ID}" = "${FIRST_VALIDATOR}" ] && [ ! -f "${GENESIS_PATH}" ]; then
    TARGET_BLOCK_TIME_MS="${KYRAX_TARGET_BLOCK_TIME_MS:-${KYRAX_BLOCK_INTERVAL_MS:-1000}}"
    if ! [[ "${TARGET_BLOCK_TIME_MS}" =~ ^[0-9]+$ ]] || [ "${TARGET_BLOCK_TIME_MS}" -lt 250 ]; then
      echo "[${NODE_ID}] ERROR: target_block_time_ms must be an integer >= 250, got '${TARGET_BLOCK_TIME_MS}'" >&2
      exit 1
    fi
    TMP_GEN="${SHARED_DIR}/.genesis.json.tmp.$$"
    jq -s --arg cid "${CHAIN_ID}" --argjson bt "${TARGET_BLOCK_TIME_MS}" '{
      chain_id: $cid,
      target_block_time_ms: $bt,
      validators: map({id: .node_id, address: .validator_address, voting_power: 100})
    }' "${IDENT_FILES[@]}" > "${TMP_GEN}"
    mv -n "${TMP_GEN}" "${GENESIS_PATH}" || rm -f "${TMP_GEN}"
  fi

  for _ in $(seq 1 60); do
    [ -s "${GENESIS_PATH}" ] && break
    sleep 0.25
  done
fi

export KYRAX_GENESIS_FILE="${GENESIS_PATH}"
exec /usr/local/bin/kyrax-node "$@"
