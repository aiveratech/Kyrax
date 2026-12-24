# KYRAX Phase 6 — Explorer & Developer Tools Raporu

- **Tarih:** 2026-12-24
- **Aşama:** Phase 6 — Explorer & Developer Tools

## Eklenen Çıktılar

- `GET /api/v1/search?q=`: Blok, işlem, doğrulayıcı ve hesap genelinde birleşik sunucu tarafı arama.
- `GET /api/v1/metrics`: Gözlemlenebilirlik ve izleme için standart JSON metrik şablonu (`SIMULATED`).
- `sdk/kyrax-client.ts`: `/api/v1/*` sözleşmesini sarmalayan tip güvenli TypeScript istemcisi.
- `ExplorerView.tsx`: Sunucu destekli **Birleşik Arama** çubuğu ve **JSON Dışa Aktarma** aracı.
- `testnet/public-testnet-checklist.md` ve `benchmarks/benchmark-plan.md`: Phase 7 hazırlık planları.

## Doğrulama ve Sınırlamalar

- Tüm Explorer ve SDK çıktıları açıkça **`SIMULATED`** modundadır; gerçek düğüm bağlantısı kurulmadan üretim/mainnet iddiası yoktur.
- `rustc`/`cargo` ve `docker` bu ortamda kurulu olmadığından Rust testleri GitHub Actions CI veya yerel Rust 1.80+ ortamında çalıştırılmalıdır.
