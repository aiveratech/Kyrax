# KYRAX Agent Task 001 — Review Report (Durable Consensus State & Full-Project Audit)

- **Status:** Updated to match the current workspace codebase; **Rust/Docker/cargo-fuzz verification NOT RUN in this container** (awaiting CI or local Rust toolchain)
- **Consensus maturity:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE` (unchanged)
- **Task specs:** `agent-tasks/001-durable-consensus-state.md`, `agent-tasks/001-runtime-failure-semantics.md`
- **Governance:** `KYRAX_AGENT_TEAM.md`

## Objective

Audit the full KYRAX workspace on top of the current multi-crate architecture, preserve durable consensus-state and header-bound `SyncResponse` hardening, fix real bugs across `kyrax-node`, `kyrax-consensus`, `fuzz`, `docker`, `server.ts`, and `DevnetMonitorView.tsx`, and document exact verification evidence without claiming unrun checks passed.

## Files changed in this audit pass

- `crates/kyrax-node/src/daemon.rs`
  - Preserved the current `AtomicFileStorage` runtime, header-bound `NetworkMessage::SyncResponse` validation, `validate_persisted` startup checks, and single-batch atomic `CONSENSUS_HEIGHT_STATE_KEY` + `VALIDATOR_WATERMARK_KEY` persistence in `try_sign_and_record_vote`.
  - Restored additive `#[serde(default)] halted: bool` and `#[serde(default)] halted_reason: Option<String>` fields on `RpcHealthResponse` and `NodeRpcStatus`, and updated `/health` via `NodeRuntime::health_snapshot()` to return HTTP `503 Service Unavailable` with `"status": "halted"` when halted.
  - Prevented untrusted peer `SyncResponse` messages from halting the node (`commit_finalized_block` now accepts `halt_on_inconsistency: bool`, passing `false` for peer `SyncResponse` and `true` for local consensus finalization); handled stale `height <= finalized_height` under `rejected_stale_messages` and non-contiguous `height != finalized_height + 1` under `rejected_invalid_messages`.
  - Tightened startup `load_finalized_blocks` validation to verify deterministic `proposer` assignment and `LATEST_STATE_ROOT_KEY` tip hash consistency.
  - Added `halted_reason` guard at entry to `try_emit_new_view`, moved `sent_new_views.insert(...)` to after `save_height_state` succeeds, stopped the outbound dialer loop on halt, skipped `PeerList` / `SyncRequest` / consensus replay in `PeerConnected` when halted, kept `Ping` -> `Pong` observability responsive, and marked `signed_phases` if `staged.record_vote` rejects an already-signed local vote to prevent 50ms log spam.
  - Used `saturating_add(1)` for `SyncRequest` `from_height` in `PeerConnected`.
  - Added 3 unit tests in `daemon_tests` (`load_finalized_blocks_rejects_state_root_mismatch`, `health_snapshot_returns_503_and_halted_flag_when_runtime_halted`, `sync_response_stale_and_gap_do_not_halt_runtime`) alongside the 4 existing tests.
- `crates/kyrax-consensus/src/lib.rs`
  - Tightened `HeightConsensusState::validate_persisted` to reject snapshots where `locked_round == Some(current_round)` but `round_state.locked_hash != locked_hash`.
- `crates/kyrax-node/src/main.rs`
  - Rejected empty `KYRAX_DATA_DIR` / `KYRAX_KEY_FILE`, validated `KYRAX_METRICS_BIND` as a `SocketAddr`, and normalized `KYRAX_VALIDATOR_MODE` with `.trim().to_ascii_lowercase()`.
- `fuzz/fuzz_targets/fuzz_qc_verify.rs`
  - Replaced dead `QuorumModel::new(Vec::new())` (which always returned `Err(EmptyValidatorSet)`) with a deterministic 4-validator synthetic `QuorumModel` so `QuorumCertificate::verify` is actually exercised.
- `docker/devnet-entrypoint.sh`
  - Replaced blind `*.json` globbing during genesis assembly with explicit validation and ordered selection over `EXPECTED_VALIDATORS`.
- `server.ts`
  - Added optional `halted` / `halted_reason` fields to `RustNodeStatus` and surfaced halted state through `/api/v1/health` (HTTP `503`), `/api/v1/network`, `/api/v1/devnet/nodes`, and `/api/v1/metrics`.
  - Fixed `/api/v1/blocks/:height` to reject non-positive heights (`h < 1`).
- `src/components/DevnetMonitorView.tsx`
  - Displayed halted state and reason clearly on live devnet cards and disabled the simulation-only start/stop toggle when `dataSource === 'LIVE_LOCAL_DEVNET'`.
- `agent-tasks/001-review-report.md` (this report).

## Consensus / security notes

- **Code inspected:** All 10 Rust crates (`kyrax-types`, `kyrax-cryptography`, `kyrax-core`, `kyrax-execution`, `kyrax-ledger`, `kyrax-storage`, `kyrax-consensus`, `kyrax-network`, `kyrax-validator`, `kyrax-node`), `fuzz/`, `docker/`, `scripts/`, `devnet/`, `server.ts`, `sdk/kyrax-client.ts`, and core portal views.
- **No consensus algorithm redesign:** Quorum formula, Ed25519/Noise XX primitives, domain separation, and `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE` maturity marker are unchanged.
- **Atomic local vote persistence note:** `try_sign_and_record_vote` uses `prepare_safe_sign_vote` and commits `CONSENSUS_HEIGHT_STATE_KEY` + `VALIDATOR_WATERMARK_KEY` together in one atomic `apply_batch` before broadcasting. On a local `AtomicFileStorage` devnet node this preserves snapshot+watermark atomicity, though an external HSM/remote signer backend in production would require persisting intent/watermark before the external signing call.

## Tests authored in `daemon.rs` (NOT executed in this container)

Existing:
1. `staged_vote_is_not_installed_when_snapshot_persistence_fails`
2. `finalization_and_next_height_snapshot_share_failure_boundary`
3. `finalized_records_require_validator_model_before_any_record_is_loaded`
4. `empty_chain_can_start_without_validator_model`

Added in this pass:
5. `load_finalized_blocks_rejects_state_root_mismatch`
6. `health_snapshot_returns_503_and_halted_flag_when_runtime_halted`
7. `sync_response_stale_and_gap_do_not_halt_runtime`

## Commands actually executed vs NOT RUN

### Executed in this container
- `bash -n scripts/verify-workspace.sh scripts/start-devnet.sh scripts/start-local-devnet.sh docker/devnet-entrypoint.sh`
- `node --check server.ts`
- JSON validation on `devnet/genesis.example.json`
- Web applet build & lint (`compile_applet` + `lint_applet`)

### NOT RUN in this container (tools unavailable)
- `cargo fmt --all -- --check` — **NOT RUN** (`cargo` missing)
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` — **NOT RUN** (`cargo` missing)
- `cargo test --workspace --all-features` — **NOT RUN** (`cargo` missing)
- Multi-process integration tests (`four_process_p2p`, `real_multinode_devnet`, `consensus_scenarios`, `four_node_devnet`, `restart_safety`, `end_to_end`) — **NOT RUN**
- Docker / Docker Compose 4-validator devnet tests — **NOT RUN** (`docker` missing)
- `cargo-fuzz` targets (`fuzz_signature`, `fuzz_vote_deserialize`, `fuzz_qc_verify`, `fuzz_frame_header`) — **NOT RUN** (`cargo` / nightly missing)
- Git push / GitHub Actions CI run — **NOT RUN** (no `.git` directory; no push/deploy/mainnet performed)

## Residual items & recommended next step

- Some documentation labels in `src/components/DeveloperPortalView.tsx` and `src/data/architectureData.ts` still reference `Rust 1.80+` while `Dockerfile` targets pinned stable with Edition 2024.
- `rustfmt --check` and `clippy` should be executed in a Rust-enabled environment because `rustc`/`cargo` are unavailable here:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
```
