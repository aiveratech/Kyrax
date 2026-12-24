# ADR-0002: Denetlenmiş Kriptografik Standartlar Politikası

- **Tarih:** 2026-12-24
- **Durum:** Kabul Edildi

## Karar

KYRAX kendi hash, imza veya şifreleme algoritmasını icat etmeyecektir. Tüm kriptografik işlemler `kyrax-cryptography` içinde sarmalanmış denetlenmiş kütüphaneler üzerinden yürütülür:

- **Özet (Hash):** SHA-256 (`sha2` crate), her bağlamda açık domain separation etiketiyle (`KYRAX_TX_SIGN_V1`, `KYRAX_TX_ID_V1`, `KYRAX_BLOCK_HEADER_V1`, `KYRAX_MERKLE_LEAF_V1`, `KYRAX_MERKLE_NODE_V1`, `KYRAX_ADDR_V1`).
- **Dijital İmza:** Ed25519 (`ed25519-dalek`), OS CSPRNG (`OsRng`) ile anahtar üretimi.
- **Anahtar Hijyeni:** `KeyPair` için `Debug` çıktısı özel anahtar baytlarını `[REDACTED]` olarak maskeler.

## Gelecek Araştırma

İlerleyen aşamalarda BLAKE3 performans karşılaştırması ve post-kuantum imza araştırmaları ayrı ADR ile değerlendirilecektir.
