# ADR-0009: HTTP Güvenlik Başlıkları ve Uçtan Uca Entegrasyon Testi

- **Tarih:** 2026-12-24
- **Durum:** Kabul Edildi (Phase 7 Hazırlık)

## Karar

1. **HTTP Güvenlik Başlıkları (`server.ts`):** `X-Content-Type-Options: nosniff` ve `Referrer-Policy: strict-origin-when-cross-origin` her yanıta eklenir. AI Studio iframe önizleme uyumluluğu nedeniyle `X-Frame-Options: DENY` kullanılmaz.
2. **Merkezi Hata Yakalama:** `/api/v1/*` için beklenmedik JSON ayrıştırma hataları stack trace sızdırmadan standart `400 INVALID_JSON` gövdesiyle yanıtlanır.
3. **Uçtan Uca Entegrasyon Testi:** `crates/kyrax-node/tests/end_to_end.rs` kriptografi, yürütme, Merkle kanıtı, konsensüs simülasyonu, genesis doğrulama ve depolama katmanlarını tek bir zincirde sınar.
