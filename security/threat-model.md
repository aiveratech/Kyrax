# KYRAX Tehdit Modeli ve Güvenlik Politikası

**Denetim Durumu:** Bağımsız güvenlik denetimi henüz yapılmamıştır (Phase 1 Foundation).

## Kriptografik Varsayımlar

- Hash: SHA-256 (`sha2` crate), domain separation zorunlu
- İmza: Ed25519 (`ed25519-dalek`), OS CSPRNG (`OsRng`)
- Özel anahtar hijyeni: Loglara, frontend koduna ve düz yapılandırma dosyalarına yazılmaz

## Temel Saldırı Yüzeyleri

| Saldırı | Etki | Planlanan Azaltma | Aşama |
| :--- | :--- | :--- | :--- |
| Çift harcama / Equivocation | Finality ihlali | `n >= 3f+1` quorum kesişimi + high-watermark guard | Phase 2–4 |
| İşlem tekrarı (Replay) | Çift yürütme | `ChainId` + katı artan `nonce` | Phase 1–3 |
| Sybil | Quorum ele geçirme | Ağırlıklı stake / validator kabul modeli | Phase 2–4 |
| Eclipse | Düğüm izolasyonu | Çeşitli peer keşfi ve eş zamanlı bağlantı limitleri | Phase 5 |
| Ağ DoS / Dev çerçeve | Bellek tüketimi | Hard frame cap (2 MiB) + rate limiting | Phase 1–5 |
| Anahtar sızıntısı | Yetkisiz imza | Redacted Debug + izole validator signer süreci | Phase 1–7 |
