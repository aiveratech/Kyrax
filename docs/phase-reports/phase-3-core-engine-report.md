# KYRAX Phase 3 — Core Engine ve Denetim Raporu

- **Tarih:** 2026-12-24
- **Aşama:** Phase 3 — Core Engine (Prototip & Denetim)

## Yapılan Kod ve API Denetimi Bulguları

1. **Rust Bağımlılık Taraması:** 10 crate'in tamamında `Cargo.toml` bağımlılıkları ile `src/lib.rs` içindeki `use` ifadeleri çapraz kontrol edildi; eksik bağımlılık tespit edilmedi (`MISSING IN CARGO: NONE`).
2. **Düzeltme — API Faz Etiketi:** `/api/v1/health` ve `/api/v1/network` yanıtlarındaki eski `Phase 1 — Foundation` etiketi güncel proje fazına güncellendi.
3. **Düzeltme — Giriş Doğrulama:** `POST /api/v1/consensus/simulate` geçersiz `scenarioId` gönderildiğinde sessizce `normal` senaryosuna düşmek yerine açık `400 INVALID_SCENARIO` hatası döndürecek şekilde sertleştirildi.
4. **Düzeltme — Deterministik Yürütme Testleri:** `kyrax-execution` crate'ine atomik blok içi işlem yürütme (`apply_block_transactions`), self-transfer testi ve farklı ekleme sırasıyla aynı `state_root` eşitlik testi eklendi.

## Eklenen Phase 3 Çıktıları

- `crates/kyrax-execution/src/lib.rs`: `apply_block_transactions`, `ExecutionReceipt`, rollback güvencesi ve genişletilmiş birim testler.
- `crates/kyrax-storage/src/lib.rs`: `put_bytes` / `get_bytes` / `latest_state_root` tip güvenli yardımcıları ve kalıcı anahtar düzeni.
- `docs/adr/ADR-0005-deterministic-execution-and-state-model.md`: `BTreeMap` vs SMT vs MPT vs Verkle veri yapısı karşılaştırması.
- Web Portalı: **Deterministik Yürütme ve State Root Simülatörü** (`ExecutionSandbox.tsx`) eklendi.

## Ortam Notu

- `tsc --noEmit`, `vite build` ve canlı `/api/v1/*` doğrulamaları başarıyla geçti.
- Bu bulut ortamında `rustc`/`cargo` ve `docker` kurulu olmadığından Rust unit testleri GitHub Actions CI veya Rust 1.80+ ortamında çalıştırılmalıdır.
