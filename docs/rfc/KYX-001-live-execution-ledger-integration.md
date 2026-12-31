# KYX-001 — Live Execution and Ledger Integration

Status: **IN PROGRESS — architecture baseline**
Safety status remains `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`.

## Current verified boundary

- `kyrax-execution` implements deterministic account transitions and state-root calculation, but is not a normal runtime dependency of `kyrax-node`.
- `kyrax-ledger` implements transaction Merkle commitments and block continuity checks, but is not a normal runtime dependency of `kyrax-node`.
- The live node currently proposes and finalizes a metadata-derived candidate hash. Its proposal and sync messages carry header metadata and a QC, not a canonical block body or signed transactions.
- The runtime persists `FinalizedBlockRecord` proofs, not transaction bodies, execution receipts, or an executable state snapshot.
- `NewTransactionHash` is only a hash announcement; it is not transaction delivery.

Therefore KYX-001 is not a simple dependency injection. It requires a versioned block-body path and a restart-safe state transition boundary.

## Required architecture

1. **Canonical block body**
   - Introduce a bounded, canonical block envelope containing the existing `BlockHeader` and ordered `SignedTransaction` list.
   - Preserve chain ID, height, round, timestamp, parent hash, proposer, transaction root, and state root commitments.
   - Enforce existing transaction and frame limits before allocation/deserialization where possible.

2. **Transaction ingress and propagation**
   - Add authenticated transaction submission and bounded transaction-pool handling.
   - Propagate transaction bodies, not only transaction hashes.
   - Deduplicate by canonical transaction hash; verify signature, sender derivation, chain ID, and resource limits before pool admission.
   - Keep ordering deterministic and independent of wall-clock arrival order.

3. **Deterministic proposal execution**
   - Proposer constructs the exact ordered transaction list.
   - Execute against a staged copy of the parent state.
   - A block is not eligible for Prepare unless every included transaction has the protocol-defined result and both transaction and state roots match the candidate header.
   - Define invalid-transaction policy explicitly; do not silently treat rejected transactions as successful block contents.

4. **Ledger validation**
   - Use `kyrax-ledger::validate_block_continuity` for parent/height/version/transaction-root checks.
   - Independently recompute execution state root and compare it with the header before voting.
   - Commit the canonical header hash, never a separate synthetic metadata hash.

5. **Atomic finalization and recovery**
   - Persist block body, execution state or deterministic replay checkpoint, ledger metadata, consensus finality record, and next-height consensus snapshot in one storage batch.
   - On restart, verify continuity, transaction root, execution root, and QC before accepting the recovered tip.
   - Missing body/state data or root mismatch must fail closed and halt startup/finality; no fallback to the legacy synthetic hash path after activation.

6. **Wire compatibility**
   - Network messages use non-self-describing bincode layouts. Any new transaction/block-body message or changed proposal/sync payload requires a protocol-version bump from v2 to v3.
   - Mixed v2/v3 validator operation is unsupported; devnet upgrade requires coordinated restart.
   - Keep the legacy v2 behavior isolated until explicit activation; never reinterpret old records as executable blocks.

## Implementation sequence and acceptance gates

- **KYX-001A — Composition and state model:** make execution and ledger runtime dependencies; define genesis account state, fee-collector configuration, storage keys, and canonical block types. No consensus behavior change.
- **KYX-001B — Transaction ingress:** bounded pool, validation, RPC submission, transaction-body P2P propagation, replay/dedup tests.
- **KYX-001C — Proposal and pre-vote validation:** canonical block-body propagation, deterministic ordering, staged execution, transaction/state root validation before Prepare.
- **KYX-001D — Finalization and persistence:** atomic block/state/QC commit, restart replay verification, sync of missing block bodies.
- **KYX-001E — Protocol v3 activation:** coordinated devnet rollout and explicit compatibility tests.

Acceptance requires all existing Rust, portal, and Docker devnet CI gates plus new multi-node tests proving identical block hashes and state roots, invalid-block rejection before voting, transaction replay resistance, crash/restart recovery, sync recovery, and no finality during a 2+2 partition.

## Non-goals for this phase

- No production/mainnet activation.
- No change to Ed25519 account/transaction/P2P identity.
- No change to SHA-256 domain-separated hashing without a separate reviewed migration.
- No BLS consensus activation; optional BLS QC remains independent of KYX-001.
- No smart-contract VM, token economics, or unreviewed state-tree migration.
