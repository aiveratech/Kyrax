# KYRAX Ledger Spesifikasyonu (Taslak)

- Blok Başlığı: `version`, `chain_id`, `height`, `round`, `timestamp_ms`, `parent_hash`, `transactions_root`, `state_root`, `proposer`
- Tekrar Önleme: `chain_id` + hesap bazlı katı artan `nonce`
- Doğrulama Yapısı: Domain-separated ikili Merkle kökü (`KYRAX_MERKLE_LEAF_V1`, `KYRAX_MERKLE_NODE_V1`)
- Deterministik Sıralama: `BTreeMap<Address, AccountState>` ile kanonik durum kökü (Phase 3'te SMT / Verkle / IAVL kıyaslaması yapılacaktır)
