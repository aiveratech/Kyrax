# KYRAX — Independent Layer 1 Blockchain

**Depo:** `https://github.com/aiveratech/Kyrax`  
**Durum:** Phase 1–7 Mühendislik Temeli, Prototipler ve Güvenlik Hazırlığı  
**Kritik Uyarı:** Bu proje henüz Mainnet, Public Testnet veya gerçek ekonomik değer taşıyan varlıklar için **hazır değildir**. Konsensüs algoritması araştırma prototipidir ve bağımsız güvenlik denetimi yapılmamıştır. Web arayüzündeki tüm zincir verileri açıkça **`SIMULATED` / `DEMO`** olarak etiketlenmiştir.

## Mimari ve İlkeler

- **Bağımsız Layer 1:** Başka bir blockchain'in çatalı veya kopyası değildir.
- **Denetlenmiş Kriptografi:** Özel algoritma yazılmaz (`sha2`, `ed25519-dalek`, `OsRng` — `ADR-0002`).
- **Modüler Rust Workspace:** 10 bağımsız crate ve her birinin kendi `README.md` dokümanı (`crates/*`).
- **Ekonomik Tarafsızlık:** Coin sembolü, maksimum arz, ödül ve ücret parametreleri araştırma tamamlanana kadar kesinleştirilmemiştir (`docs/economics/token-model-research.md`).

## Tamamlanan Aşamalar ve Kayıtlar

| Aşama | Özet | Rapor / ADR |
| :--- | :--- | :--- |
| **Phase 1 — Foundation** | 10 crate workspace, Docker, CI, portal | `phase-1-foundation-report.md` · `ADR-0001..0003` |
| **Phase 2 — Protocol Research** | 10 konsensüs sorusu, invariantlar, Merkle kanıt | `phase-2-research-report.md` · `ADR-0004` |
| **Phase 3 — Core Engine** | Atomik yürütme, receipts, state modeli | `phase-3-core-engine-report.md` · `ADR-0005` |
| **Phase 4 — Consensus Prototype** | `sim.rs` Byzantine koşucu, Round Runner | `phase-4-consensus-prototype-report.md` · `ADR-0006` |
| **Phase 5 — Local Devnet** | 4 düğümlü `docker-compose.yaml`, `GenesisConfig` | `phase-5-local-devnet-report.md` · `ADR-0007` |
| **Phase 6 — Explorer & Dev Tools** | `/api/v1/search`, `/api/v1/metrics`, TypeScript SDK | `phase-6-explorer-devtools-report.md` · `ADR-0008` |
| **Phase 7 — Security Prep** | `end_to_end.rs`, fuzz planı, güvenlik başlıkları | `phase-7-security-testnet-report.md` · `ADR-0009` |

## Hızlı Başlangıç

### Web Developer Portal & Simülasyon API (`Node.js 22+`)
```bash
npm install
npm run dev
```

### Rust Workspace Doğrulama (`Rust 1.80+`)
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

### 4 Doğrulayıcılı Yerel Devnet (`Docker Compose v2`)
```bash
./scripts/start-devnet.sh
```

## Dokümantasyon Bağlantıları
- Whitepaper taslağı: [`whitepaper/kyrax-whitepaper-draft-v0.1.md`](./whitepaper/kyrax-whitepaper-draft-v0.1.md)
- OpenAPI v1 sözleşmesi: [`docs/api/openapi-v1.yaml`](./docs/api/openapi-v1.yaml)
- TypeScript SDK: [`sdk/kyrax-client.ts`](./sdk/kyrax-client.ts)
- Güvenlik politikası: [`SECURITY.md`](./SECURITY.md)
- Katkı rehberi: [`CONTRIBUTING.md`](./CONTRIBUTING.md)
- Lisans önerisi: [`LICENSE_RECOMMENDATION.md`](./LICENSE_RECOMMENDATION.md)
