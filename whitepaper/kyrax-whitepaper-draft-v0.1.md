# KYRAX Teknik Whitepaper Taslağı v0.1

**Durum:** Araştırma Taslağı — Deneysel ve formal kanıt tamamlanmadan özgünlük veya üretim güvenliği iddiası içermez.

## 1. Özet ve Tasarım İlkeleri
KYRAX, bağımsız, açık, izin gerektirmeyen (public/permissionless) bir Layer 1 dijital altyapı protokolü olarak tasarlanmaktadır. Başka bir blockchain kod tabanının çatalı değildir; Bitcoin, Ethereum, Solana, Cosmos, Polkadot, Tendermint/CometBFT, HotStuff ve Avalanche yalnızca karşılaştırmalı teknik referanslardır.

## 2. Modüler Mimari
10 bağımsız Rust crate'i (`kyrax-types`, `kyrax-cryptography`, `kyrax-core`, `kyrax-storage`, `kyrax-execution`, `kyrax-ledger`, `kyrax-consensus`, `kyrax-network`, `kyrax-validator`, `kyrax-node`) sıkı bağlantı olmadan açık trait sınırlarıyla ayrılmıştır (bkz. `ADR-0001`).

## 3. Kriptografik Standartlar
KYRAX kendi kriptografisini icat etmez. Denetlenmiş `sha2` (domain-separated SHA-256), `ed25519-dalek` (Ed25519) ve `OsRng` kullanılır (bkz. `ADR-0002`). Özel anahtarlar loglarda `[REDACTED]` olarak maskelenir.

## 4. Ledger ve Deterministik Yürütme
Tüm dürüst doğrulayıcılar aynı geçerli girdi dizisinden aynı `state_root` sonucunu üretmek zorundadır. Phase 3 prototipinde kanonik `BTreeMap` ve domain-separated ikili Merkle ağacı kullanılır; üretim state trie seçimi (SMT vs MPT vs Verkle) performans benchmarklarıyla kararlaştırılacaktır (bkz. `ADR-0005`).

## 5. Konsensüs Araştırması
Kısmi senkronizasyon altında `n >= 3f + 1` quorum kesişim ilkesi (`Q = floor(2W/3) + 1`), kilitli blok kuralı ve `EquivocationEvidence` mekanizması araştırılmaktadır (bkz. `ADR-0004`, `ADR-0006`). Formal TLA+ doğrulaması ve adversariyal ağ testleri zorunlu geçiş kapısıdır.

## 6. Ekonomik Model (Açık Araştırma)
Native coin sembolü, maksimum arz, blok ödülleri, ücret piyasası ve slashing katsayıları araştırma tamamlanana kadar kesinleştirilmemiştir (bkz. `docs/economics/token-model-research.md`).

## 7. Yol Haritası ve Güvenlik Kapısı
Phase 1–7 boyunca her aşama kendi ADR ve doğrulama raporuyla kayıt altına alınmıştır. Public Testnet öncesinde bağımsız üçüncü taraf güvenlik denetimi, CI `cargo test`, fuzzing ve 7 günlük 4+ düğüm Devnet soak testi zorunludur.
