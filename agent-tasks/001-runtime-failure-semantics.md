# KYRAX Task 001 — Runtime Failure Semantics Addendum

## Runtime control-flow findings

The current node runtime has three properties that must shape the implementation:

1. `NodeRuntime::progress_consensus` and `NodeRuntime::handle_network_message` return `()`. The main event loop invokes them on inbound messages and every 50 ms. A persistence failure cannot currently propagate to the daemon loop.
2. The daemon's main loop is unconditional. Merely logging a storage failure or returning from one helper does not stop future consensus ticks or inbound consensus processing.
3. `NodeRuntime` owns the peer broadcast handles. Any fail-closed design must prevent consensus broadcasts and consensus message replay after the halt condition is set; otherwise a previously queued or later path may still emit a vote.

## Required implementation shape

- Add an explicit, sticky runtime safety state (for example, a typed halted reason) to `NodeRuntime`. It must not be cleared during the process lifetime.
- Make safety-relevant mutation helpers return `Result` and propagate errors through `handle_network_message`, `progress_consensus`, and the main event loop.
- On the first safety-state persistence failure, set the sticky halt state before returning. The event loop must stop invoking consensus progress and must reject/ignore further consensus-affecting inbound messages. Non-consensus observability and peer-disconnect handling may remain available.
- Guard every consensus broadcast/replay path, including new-peer state sharing, so a halted node cannot emit an unpersisted vote, NewView, or proposal that depends on uncommitted safety state.
- Do not conflate ordinary invalid peer messages with local storage failures. Invalid peer messages may be rejected and counted; local persistence failure is a node-fatal safety event.
- Keep storage errors visible in logs and health/status output without exposing secrets.

## Atomicity and state mutation rule

A state transition must not leave the live in-memory state advanced when its durable write fails. Implement each transition against a staged clone:

1. Clone the current `HeightConsensusState`.
2. Apply the proposed mutation to the staged clone.
3. Persist the staged clone.
4. Only after successful persistence, replace the live state with the staged clone.
5. Only after step 4 may dependent messages be broadcast or dependent consensus work proceed.

This rule applies to local vote recording, inbound vote recording, NewView application, round advancement, and buffered-vote replay. A signing watermark may be advanced before signing under the existing write-before-sign rule; if the subsequent height-state persistence fails, the node must halt and must not broadcast the signed vote.

## Finalization crash consistency

The finalized block record and latest-height metadata are currently persisted together in one storage batch. The active height-state snapshot is persisted separately. Define recovery so that:

- A finalized record at height H is authoritative only after its QC is verified against the configured chain and validator set.
- If latest finalized height is H and a persisted height state exists, that state must be for H+1, the same chain, and not finalized.
- If no height-state snapshot exists, creating H+1 state is permissible only when the finalized ledger is internally consistent and no signing watermark indicates activity at or beyond H+1 that requires a missing safety snapshot. Otherwise startup must fail closed.
- A crash after finalized-record commit but before next-height snapshot commit must recover H+1 deterministically without losing the finalized QC; this recovery transition must be explicitly tested.
- A persisted snapshot for any other height, chain, or finalized condition must not be silently discarded.

## Acceptance evidence

The implementation is incomplete until tests demonstrate:
- sticky halt behavior across repeated timer ticks and inbound events;
- no consensus broadcast after halt;
- staged state is not installed in memory after failed persistence;
- startup behavior for missing snapshot, mismatched snapshot, and watermark/snapshot disagreement;
- finalization recovery across the crash window described above.
