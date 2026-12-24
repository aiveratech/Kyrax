# kyrax-core

Değişmez temel blok ve işlem veri modelleri.

- **Sorumluluk:** `TransactionPayload`, `SignedTransaction`, `BlockHeader`, `Block` ve deterministik `bincode` serileştirme.
- **İç Bağımlılıklar:** `kyrax-types`, `kyrax-cryptography`.
- **Hata Yönetimi:** `CoreError` (`Serialization`, `SenderAddressMismatch`, `InvalidSignature`).
- **Testler:** `signed_transaction_verifies_valid_sender`, `block_header_hash_is_deterministic`.
