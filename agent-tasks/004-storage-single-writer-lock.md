# P4 — Single-Writer Storage Lock Design

Status: IMPLEMENTED ON P4 BRANCH / NEW TESTS ADDED — CI VALIDATION PENDING

Target branch: `security/p4-single-writer-lock`
Base: P3 commit `52b7a74c94b85ab1c36b60f3c2abd2e8b5295e21`

## Problem

`AtomicFileStorage::open` loads a snapshot into process memory. `apply_batch` stages updates from that in-memory map and atomically replaces the snapshot. Atomic rename prevents partial-file visibility, but it does not prevent two independently opened storage instances from overwriting each other's updates using stale in-memory state.

## Proposed contract

- Enforce one writable `AtomicFileStorage` owner per snapshot path.
- Acquire an exclusive process-level lock before reading the snapshot.
- Hold the lock for the complete lifetime of the `AtomicFileStorage` instance.
- Fail closed if the lock cannot be acquired; do not silently continue without locking.
- Keep lock acquisition and all snapshot path operations anchored to the already-open parent directory descriptor on Unix.
- Do not change storage serialization, checksum format, cryptographic primitives, or consensus behavior.

## Unix implementation

- `SecureSnapshotPath::open` opens a stable sibling lock file relative to the retained parent directory descriptor before any snapshot read.
- The lock is acquired using non-blocking exclusive `flock`; the descriptor remains owned by `SecureSnapshotPath` and the lock inode is never unlinked.
- Symlink, non-regular, wrong-owner, and group/other-accessible lock files are rejected.
- The non-Unix fallback remains unlocked; no cross-platform guarantee is claimed.

## Original Unix implementation direction

- Derive a stable sibling lock filename from the snapshot filename (for example, `.snapshot.stg.lock`).
- Open it relative to the retained parent directory descriptor with `openat`, `O_CREAT | O_RDWR | O_NOFOLLOW | O_CLOEXEC`, and restrictive mode `0600`.
- Verify the opened lock object is a regular file; reject symlinks and special files.
- Acquire a non-blocking exclusive advisory lock (e.g. `flock(LOCK_EX | LOCK_NB)`) before opening/reading the snapshot.
- Retain the lock file descriptor in `SecureSnapshotPath` until the storage object is dropped.
- Never unlink the lock file on drop: removing a lock inode while another process has it open can create split-lock races.
- Treat lock contention as a clear I/O/open error. A bounded wait policy may be considered later, but must not silently bypass the lock.

## Non-Unix behavior

The current non-Unix path-based fallback has no equivalent lock guarantee. Do not claim cross-platform single-writer protection until a platform-specific implementation and tests exist. P4 must either implement and test a supported non-Unix lock primitive or explicitly document that the guarantee is Unix-only and fail closed where the platform contract requires it. Do not introduce an unreviewed dependency solely to imply portability.

## Required tests

1. First open acquires the lock and reads/creates the snapshot.
2. Second independent open of the same snapshot fails while the first instance is alive.
3. After the first instance is dropped, a second open succeeds and sees the first instance's committed data.
4. Separate OS processes contend for the same lock (not just threads).
5. Lock path symlink is rejected without following it.
6. Lock path FIFO/directory is rejected without blocking; Linux character-device lock paths are rejected when the test environment permits creating device nodes (the test skips only when the OS denies mknod).
7. A parent-directory path replacement does not redirect lock or snapshot operations.
8. Lock contention does not mutate snapshot bytes (regression test added).
9. Normal child-process exit releases the OS lock; a separate SIGKILL test verifies forced process termination releases the OS lock and leaves the stable lock file reusable.
10. Different snapshot paths in the same directory can be opened independently.

## Review boundaries

- Advisory locking only coordinates cooperating processes; it does not defend against a malicious process that ignores the lock and has write permission to the storage directory.
- The lock file must remain stable and must not be deleted during normal cleanup.
- A lock is per snapshot path, not per directory.
- The implementation must be checked for the exact semantics of the target OS and filesystem; network filesystems may have different locking guarantees.
- Do not change consensus or cryptographic behavior.
- No merge, release, deployment, or mainnet action.
- Project status remains `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`.

## Acceptance gate

No P4 completion claim until formatting, Clippy, storage unit tests, multi-process contention tests, full workspace tests, and the existing multi-validator/devnet CI suite pass on the final P4 head commit.
