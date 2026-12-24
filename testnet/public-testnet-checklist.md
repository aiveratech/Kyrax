# KYRAX Public Testnet Hazırlık Kontrol Listesi (Phase 7)

Public Testnet açılmadan önce **tümü zorunludur**:

- [ ] `cargo fmt`, `cargo clippy -D warnings` ve `cargo test --workspace` CI üzerinde tamamen yeşil
- [ ] Bağımsız üçüncü taraf kriptografi ve konsensüs güvenlik denetimi tamamlandı
- [ ] TLA+ / model checking ile safety ve liveness invariantları doğrulandı
- [ ] `4+` düğümlü Docker Devnet en az 7 gün kesintisiz ve çatallanmasız çalıştı
- [ ] P2P DoS / Sybil / Eclipse stres testleri tamamlandı
- [ ] Fuzz testing (`kyrax-core`, `kyrax-network`, `kyrax-execution`) kritik çökme bulmadı
- [ ] Coin sembolü, maksimum arz ve slashing parametreleri ekonomik araştırma onayı aldı
- [ ] Gerçek ekonomik değer taşımayan ayrı `chain_id` (`kyrax-public-testnet-1`) tanımlandı
