# ADR-0008: Birleşik Arama API'si ve TypeScript SDK Ayrıştırması

- **Tarih:** 2026-12-24
- **Durum:** Kabul Edildi (Phase 6)

## Karar

- Block Explorer arama deneyimi tek bir uç noktada (`GET /api/v1/search?q=`) toplanır; blok yüksekliği, blok hash, işlem hash, validator ID veya hesap adresi aynı sorgudan sınıflandırılır.
- Geliştirici ekosistemi için `sdk/kyrax-client.ts` ince istemci katmanı eklendi; tüm çağrılar `ApiEnvelope<T>` (`dataSource`, `isLiveBlockchain`, `apiVersion`) garantisini korur.
- `GET /api/v1/metrics` gelecekteki Prometheus/OpenTelemetry ihracatçısı için temel gözlemlenebilirlik sözleşmesini tanımlar.
