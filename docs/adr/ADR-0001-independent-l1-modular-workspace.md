# ADR-0001: Bağımsız Layer 1 ve Modüler Rust Workspace

- **Tarih:** 2026-12-24
- **Durum:** Kabul Edildi (Phase 1)

## Bağlam

KYRAX, mevcut bir blockchain kod tabanının çatalı olmadan bağımsız bir Layer 1 protokolü olarak tasarlanmaktadır.

## Karar

Tek bir monolitik crate yerine 10 bağımsız sorumluluğa ayrılmış Cargo Workspace (`kyrax-types`, `kyrax-cryptography`, `kyrax-core`, `kyrax-storage`, `kyrax-execution`, `kyrax-ledger`, `kyrax-consensus`, `kyrax-network`, `kyrax-validator`, `kyrax-node`) kullanılacaktır.

## Gerekçe ve Sonuçlar

- Modül sınırları trait arayüzleriyle sabitlenir ve derleme zamanında döngüsel bağımlılıklar engellenir.
- `kyrax-storage`, `kyrax-consensus` ve `kyrax-network` ilerleyen aşamalarda çekirdek veri modellerini bozmadan değiştirilebilir veya karşılaştırmalı olarak kıyaslanabilir.
