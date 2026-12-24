# kyrax-types

KYRAX workspace genelinde paylaşılan bağımsız ilkel veri tipleri.

- **Sorumluluk:** `Hash256`, `Address`, `BlockHeight`, `Nonce`, `Round`, `TimestampMs`, `BaseUnit`, `ChainId`, `TypeError`.
- **İç Bağımlılıklar:** Yok (yaprak crate).
- **Dış Bağımlılıklar:** `serde`, `thiserror`, `hex`.
- **Hata Yönetimi:** `TypeError` (`InvalidHex`, `InvalidLength`, `InvalidChainId`).
- **Testler:** `hash_hex_roundtrip`, `hash_hex_rejects_wrong_length`, `chain_id_rejects_empty`.
