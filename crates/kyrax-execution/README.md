# kyrax-execution

Deterministik işlem yürütme motoru.

- **Sorumluluk:** `AccountState`, `DeterministicState` (`BTreeMap` kanonik sıralı), `apply_transaction`, atomik `apply_block_transactions`, `ExecutionReceipt`, `state_root`.
- **İç Bağımlılıklar:** `kyrax-types`, `kyrax-core`, `kyrax-cryptography`.
- **Hata Yönetimi:** `ExecutionError` (`InvalidTransaction`, `ChainIdMismatch`, `InvalidNonce`, `InsufficientBalance`, `ArithmeticOverflow`).
- **Testler:** `deterministic_transfer_and_replay_rejection`, `self_transfer_charges_only_fee_and_increments_nonce`, `state_root_is_independent_of_insertion_order`, `block_batch_records_receipts_and_isolates_invalid_tx`.
