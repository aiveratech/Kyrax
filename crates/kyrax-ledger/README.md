# kyrax-ledger

Bağımsız defter doğrulama ve Merkle kanıt katmanı.

- **Sorumluluk:** Second-preimage korumalı domain-separated ikili Merkle kökü (`compute_merkle_root`), dahil olma kanıtı (`MerkleProof`, `generate_merkle_proof`, `verify_merkle_proof`), zincir sürekliliği (`validate_block_continuity`).
- **İç Bağımlılıklar:** `kyrax-types`, `kyrax-cryptography`, `kyrax-core`, `kyrax-execution`.
- **Hata Yönetimi:** `LedgerError` (`HeightOverflow`, `InvalidHeight`, `ParentHashMismatch`, `TransactionsRootMismatch`, `Core`).
- **Testler:** `merkle_root_changes_with_leaf_order`, `merkle_inclusion_proof_roundtrip_and_tamper_rejection`, `validate_block_continuity_accepts_valid_empty_block`.
