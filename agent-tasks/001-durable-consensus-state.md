# KYRAX Agent Task 001 — Durable Consensus State

- **Priority:** Critical
- **Status:** Investigation required; no production-safety claim
- **Affected area:** `crates/kyrax-node/src/daemon.rs`, `crates/kyrax-validator/src/lib.rs`, consensus state serialization
- **Consensus maturity:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`

## Objective

Ensure a validator never continues consensus participation after it fails to durably persist safety-relevant consensus state, and ensure restart cannot silently discard a persisted lock or accept state inconsistent with the configured chain and finalized ledger.

## Evidence observed on current main

1. In `NodeRuntime::try_sign_and_record_vote`, the node records its own signed vote into `hstate`, then calls `ValidatorNode::save_height_state` with the result discarded using `let _ = ...`. It broadcasts the vote after that call regardless of whether persistence succeeded.
2. In `NodeRuntime::try_emit_new_view`, an accepted NewView mutates in-memory height state, then its persistence result is discarded before broadcasting.
3. In `NodeRuntime::commit_finalized_block`, the finalized block and latest height are persisted first; the in-memory state advances to the next height, then saving the next-height consensus snapshot is best-effort. This path needs explicit restart invariants and failure behavior.
4. During startup, `load_height_state` errors are propagated, but a successfully decoded state that does not satisfy `height == finalized_height + 1 && finalized_hash.is_none()` is silently replaced with a fresh state. This can discard a previously persisted lock or other safety-relevant state without an operator-visible error.
5. The validator signing watermark has write-before-sign persistence, but it is not a substitute for durable consensus lock/QC state across rounds.
6. In `NodeRuntime::handle_network_message`, an accepted inbound `ConsensusVote` mutates `hstate` through `record_vote`, then ignores the result of `save_height_state`. This is another safety-state persistence failure path, independent of local vote signing.
7. An accepted inbound `NewView` also mutates `hstate` and ignores the persistence result. The local NewView and inbound NewView paths therefore both need fail-closed handling.
8. `progress_consensus` replays buffered future votes into `hstate` and can mutate lock/QC state without an immediately checked durable write. The persistence boundary must cover every state mutation path, not just message handlers.

These observations identify unsafe error-handling and recovery behavior to investigate. They do not, by themselves, prove a finalized conflicting block or a live consensus safety violation.

## Required design

- Define explicit invariants for the relationship between:
  - latest finalized height and finalized block record;
  - active height state and chain ID;
  - locked hash, locked QC, precommitted hash, finalized hash;
  - validator signing watermark.
- Inventory every path that mutates safety-relevant `HeightConsensusState`, including local votes, inbound votes, NewView, buffered-vote replay, round advancement, and finalization.
- Fail closed on any persistence failure affecting safety-relevant consensus state.
- A vote must not be broadcast until the state required to safely recover from that vote is durably committed.
- A failed state write must halt further consensus participation for that process; it must not merely log and continue. The halt must cover local progress, inbound consensus mutations, and message rebroadcast/replay paths.
- On restart, reject inconsistent, wrong-chain, corrupt, or unexpectedly stale safety state with a clear startup error. Do not silently replace it with a fresh state unless a formally justified recovery rule proves that safe.
- Preserve finalized-block recovery semantics and avoid introducing a state where latest height and height-state snapshot disagree. Define crash points and recovery behavior around finalization explicitly.
- Keep the maturity marker unchanged.

## Required tests

1. Inject a storage failure while persisting the post-vote height state; assert no vote is broadcast and the node halts consensus participation.
2. Inject a storage failure while persisting an accepted inbound vote; assert the node halts before processing further consensus work.
3. Inject a storage failure while persisting an accepted local NewView; assert no NewView is broadcast and the node halts consensus participation.
4. Inject a storage failure while persisting an accepted inbound NewView; assert the node halts.
5. Restart with a persisted lock and verify the lock and QC are restored exactly.
6. Restart with a wrong-chain height state and assert startup fails closed.
7. Restart with a state whose height conflicts with the finalized-height metadata and assert startup fails closed or follows a separately reviewed, formally specified recovery path.
8. Inject failure during post-finalization next-height state persistence and verify restart recovers from the finalized block record without signing an unsafe vote.
9. Verify buffered-vote replay cannot mutate safety state without durable persistence.
10. Verify write ordering: durable state write completes before any corresponding consensus message is broadcast.
11. Run the complete Rust workspace, multi-process P2P, and Docker devnet CI suites.

## Review assignments

- **Architect:** Specify state invariants and recovery transitions before code changes.
- **Rust Engineer:** Implement minimal fail-closed persistence and startup validation.
- **Consensus Auditor:** Challenge lock carry-over and round/height safety under crash/restart.
- **Security Auditor:** Review corruption, partial writes, rollback, and chain separation.
- **Network Engineer:** Verify no vote/NewView leaks before durable persistence.
- **QA Engineer:** Add deterministic fault-injection and restart regression tests.
- **DevOps Engineer:** Verify CI exercises the new failure scenarios.
- **Independent Reviewer:** Attempt to falsify the claimed safety properties and review the diff independently.

## Acceptance criteria

- All required fault-injection and restart tests pass.
- No persistence error on safety-relevant state is ignored.
- No consensus message is broadcast before its required durable state transition.
- Startup rejects inconsistent safety state rather than silently resetting it.
- All relevant CI jobs pass.
- Review report lists any remaining assumptions and limitations.

## Scope restrictions

No mainnet deployment, public-network launch, token issuance, validator key generation for real funds, consensus algorithm redesign, or production-safety claim is authorized by this task.
