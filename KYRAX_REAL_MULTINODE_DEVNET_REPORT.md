# KYRAX — Gerçek Çok Düğümlü Blockchain Node Motoru ve Yerel Devnet Raporu

- **Protokol Güvenlik Durumu:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`
- **Hedef Depo:** `https://github.com/aiveratech/Kyrax`
- **Mimari Durumu:** 10 Rust crate (`kyrax-types`, `kyrax-cryptography`, `kyrax-core`, `kyrax-consensus`, `kyrax-execution`, `kyrax-ledger`, `kyrax-storage`, `kyrax-network`, `kyrax-validator`, `kyrax-node`) + Express/React Web Portal korundu.
- **Yayın / Dağıtım / Mainnet:** Yapılmadı (`is_live_blockchain: false`). Gizli anahtar, seed veya API token üretilmedi/depoya eklenmedi.

---

## 1. Gerçek Çalışan ve Kanıtlanmış Özellikler

### A. Gerçek Çoklu İşletim Sistemi Süreci (`kyrax-node-1` .. `kyrax-node-4`)
Her node bağımsız bir OS süreci olarak çalıştırıldı ve aşağıdakilere sahip olacak şekilde doğrulandı:
- Bağımsız `node_id`, kalıcı `validator.key` (0o600 izinli Ed25519 dosya anahtarı), `p2p_static.key` (Noise XX P2P kimliği), ayrı veri dizini ve ayrı kalıcı `SigningWatermark` deposu.
- Bağımsız P2P TCP portu (`26656`, `26666`, `26676`, `26686`), RPC HTTP portu (`26657`, `26667`, `26677`, `26687`) ve Prometheus metrik portu (`9101`, `9102`, `9103`, `9104`).
- Gerçek Noise XX şifreli TCP P2P ağ katmanı üzerinde eş keşfi (bootstrap + peer-exchange), imzalı `ConsensusVote` (`Prepare` -> `PreCommit` -> `Commit`) oylaması, `QuorumCertificate` paylaşımı ve kalıcı blok sonlandırma.
- Yeniden başlatma sırasında `SigningWatermark`, blok başlıkları, Commit QC kanıtları ve yüksekliğin diskten geri yüklenmesi ve aynı `(height, round, phase)` için çift imzanın engellenmesi.

### B. Gerçek Node RPC ve Metrik Uç Noktaları (`crates/kyrax-node/src/daemon.rs`)
Her `kyrax-node` süreci üzerinde doğrulanan HTTP uç noktaları:
1. `GET /health`
2. `GET /status`
3. `GET /api/v1/blocks` ve `GET /api/v1/blocks/:height` (ayrıca `/block/:height`)
4. `GET /api/v1/validators`
5. `GET /api/v1/peers`
6. `GET /metrics` (ayrı metrik portu üzerinden Prometheus çıktısı)

### C. Web Portal Canlı Devnet Entegrasyonu (`server.ts`, `src/*`)
- Web Portal API katmanı (`server.ts`) yapılandırılan `KYRAX_NODE_RPCS` (varsayılan `http://127.0.0.1:26657..26687`) düğümlerini gerçek zamanlı sorgular.
- Düğümler çalışıyorken `/api/v1/health`, `/api/v1/network`, `/api/v1/blocks`, `/api/v1/blocks/:height`, `/api/v1/validators`, `/api/v1/peers`, `/api/v1/devnet/nodes` ve `/api/v1/metrics` uçları `dataSource: "LIVE_LOCAL_DEVNET"` ile gerçek Rust düğüm yanıtlarını döner.
- Hiçbir yerel düğüm yanıt vermediğinde portal sahte canlılık iddiasında bulunmaz; açıkça `dataSource: "DISCONNECTED"`, `rustNodeConnected: false` ve `SIMULATED` uyarısı gösterir.

### D. Docker Olmayan Linux Yerel Devnet Başlatıcısı (`scripts/start-local-devnet.sh`)
- Bu ortamda Docker kurulu olmadığı için doğrudan Linux üzerinde 4 gerçek `kyrax-node` OS sürecini başlatan, doğrulayan ve temiz şekilde durduran `./scripts/start-local-devnet.sh {start|status|stop|--smoke-test}` aracı eklendi ve canlı çalıştırıldı.

---

## 2. Değiştirilen ve Oluşturulan Dosyalar

| Dosya | Amaç |
|---|---|
| `crates/kyrax-node/src/daemon.rs` | `/health`, `/status`, `/api/v1/blocks`, `/api/v1/blocks/:height`, `/api/v1/validators`, `/api/v1/peers`, `/metrics` HTTP uç noktaları ve genesis validator listesi |
| `crates/kyrax-node/tests/real_multinode_devnet.rs` | 4 gerçek OS süreci üzerinde 12 zorunlu senaryo + 6 RPC uç noktası uçtan uca entegrasyon testi |
| `scripts/start-local-devnet.sh` | Docker olmadan Linux üzerinde 4 gerçek `kyrax-node-1..4` sürecini başlatma ve `--smoke-test` doğrulaması |
| `docker/devnet-entrypoint.sh`, `docker-compose.yaml`, `scripts/start-devnet.sh` | Container ve node kimliklerinin `kyrax-node-1..4` ile hizalanması, `/health` healthcheck ve `KYRAX_NODE_RPCS` desteği |
| `.github/workflows/ci.yml` | `real_multinode_devnet` ve `bash -n scripts/start-local-devnet.sh` adımlarının CI'a eklenmesi |
| `.gitignore` | Geçici çalışma dizini `.local-devnet/`, `*.key`, `*.stg` yoksayma kuralları |
| `src/types/kyrax.ts`, `server.ts`, `src/App.tsx`, `src/components/OverviewView.tsx`, `src/components/DevnetMonitorView.tsx` | Canlı Rust RPC okuma (`LIVE_LOCAL_DEVNET`) ve çevrimdışı (`DISCONNECTED` / `SIMULATED`) dürüst durum gösterimi |
| `KYRAX_REAL_MULTINODE_DEVNET_REPORT.md` | Bu teknik doğrulama raporu |

---

## 3. Çalıştırılan Komutlar ve Gerçek Test Sonuçları

| Kontrol / Komut | Sonuç | Kanıt Özeti |
|---|---|---|
| `bash -n scripts/start-local-devnet.sh scripts/start-devnet.sh scripts/verify-workspace.sh docker/devnet-entrypoint.sh` | **BAŞARILI (exit 0)** | Tüm shell betikleri sözdizimi hatasız |
| `cargo fmt --all -- --check` | **BAŞARILI (exit 0)** | Format uyumlu |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | **BAŞARILI (exit 0)** | Uyarı/hata yok |
| `cargo build --workspace --release` | **BAŞARILI (exit 0)** | Release ikili dosyaları derlendi |
| `cargo test --workspace --all-features` | **BAŞARILI (64 / 64 geçti, 0 başarısız, 0 atlanan)** | Tüm unit, kripto, konsensüs, storage, restart, P2P ve devnet testleri |
| `cargo test --release -p kyrax-node --test real_multinode_devnet -- --nocapture` | **BAŞARILI (1 / 1 geçti, 14.44s)** | `All 12 real OS-process devnet scenarios passed; healed height=6 hash=0x66af0eaa8be04b09be924a05b28b09ef2807a7a3454a6496213d198928158877` |
| `./scripts/start-local-devnet.sh --smoke-test` | **BAŞARILI (exit 0)** | 4 ayrı OS süreci P2P mesh kurdu (`peers=3`), `#1..#3` aynı blok hash'lerinde uzlaştı |
| Web Portal HTTP doğrulaması (`http://127.0.0.1:3000/api/v1/*`) | **BAŞARILI** | Düğümler kapalıyken `dataSource="DISCONNECTED"`; düğümler açıkken `dataSource="LIVE_LOCAL_DEVNET"`, `connectedRpc="http://127.0.0.1:26657"` |
| `npm run lint` (`tsc --noEmit`) & `npm run build` | **BAŞARILI (exit 0)** | Frontend ve sunucu TypeScript kontrolleri + Vite üretimi hatasız |

### `real_multinode_devnet` İçindeki 12 Senaryo Doğrulaması
1. **4 bağımsız OS sürecinin ayağa kalkması:** Doğrulandı (`kyrax-node-1..4`).
2. **Gerçek Noise XX TCP P2P keşfi ve ağ bağlantısı:** Doğrulandı (her düğüm `connected_peers = 3`).
3. **İlk blokların BFT oylama ile sonlanması:** Doğrulandı (`Prepare -> PreCommit -> Commit`).
4. **4 düğümde aynı yükseklikte özdeş blok hash'i:** Doğrulandı (`height=2` için tek hash, Commit QC imza doğrulamalı).
5. **1 düğüm kapatma (`kyrax-node-4` SIGKILL/stop):** Doğrulandı (`peers=2`).
6. **Kalan 3 düğümle quorum (3/4 = 300 >= 267 güç) sonlandırması:** Doğrulandı (`height >= 3`).
7. **Kapanan düğümün yeniden başlaması ve senkronizasyonu:** Doğrulandı (`kyrax-node-4` `peers=3` ve `#3` blok hash'ini eşitledi).
8. **Gerçek 2v2 OS süreci ağ bölünmesi ve yeniden birleşme:** Doğrulandı (`{node-1, node-2}` ve yalıtılmış `{node-3, node-4}` taraflarının hiçbirinde quorum sağlanmadığı ve `finalized_height` artmadığı, birleşme sonrasında ise `healed height=6 hash=0x66af0eaa8be04b09be924a05b28b09ef2807a7a3454a6496213d198928158877` üzerinde 4 düğümün uzlaştığı kanıtlandı).
9. **Sahte Ed25519 imzalı oy reddi:** Doğrulandı (`rejected_invalid_messages` arttı).
10. **Eski yükseklik oyu ve tekrarlanan (replay) mesaj reddi:** Doğrulandı (`rejected_stale_messages` arttı).
11. **Aynı yükseklikte çift finalizasyon / geçersiz Commit QC enjeksiyonu reddi:** Doğrulandı.
12. **Yeniden başlatma sonrası watermark ve durum korunumu:** Doğrulandı (`watermark.last_height >= 2`, kalıcı ledger geri yüklendi).

---

## 4. Dört Node'dan Alınan Gerçek Log Örnekleri (`./scripts/start-local-devnet.sh --smoke-test`)

Aşağıdaki satırlar geçici yerel devnet çalıştırması sırasında oluşan `.local-devnet/logs/kyrax-node-{1..4}.log` dosyalarından birebir alınmıştır (test sonrası geçici `.local-devnet/` dizini ve geçici `.key` dosyaları temizlenmiştir):

```text
=== NODE 1 (P2P 127.0.0.1:26656 | RPC 127.0.0.1:26657 | peer_bae7d6eba626a7b10a5275e2af7002c8) ===
2026-12-24T22:26:26.113410Z  INFO kyrax_node::daemon: KYRAX real P2P node daemon started. node_id=kyrax-node-1 network=local-devnet chain_id=kyrax-local-devnet-0 p2p_listen=127.0.0.1:26656 rpc_listen=127.0.0.1:26657 peer_id=peer_bae7d6eba626a7b10a5275e2af7002c8 validator_address=kyx1_2b2eba17aba1e3b36b3b1eceaf917e9f5f310592c84d4aee62ac0cbb7b49b9aa key_backend=DevnetFile watermark_height=0 watermark_round=0 restored_finalized_height=0 consensus_active=true consensus_status=RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE
2026-12-24T22:26:26.689004Z  INFO kyrax_node::daemon: Finalized block persisted with verified Commit QC. node_id=kyrax-node-1 finalized_height=1 finalized_hash=0xdf76bf6ed7a7930ae877c1c7da200cd90628dc01298804181cbd509f1d69d135
2026-12-24T22:26:27.029646Z  INFO kyrax_node::daemon: Finalized block persisted with verified Commit QC. node_id=kyrax-node-1 finalized_height=2 finalized_hash=0xf7aeb78b1a319ff1db081eea0fd7907b8cb8b17642aaf5c00581fcfe97c5d2a5
2026-12-24T22:26:27.380146Z  INFO kyrax_node::daemon: Finalized block persisted with verified Commit QC. node_id=kyrax-node-1 finalized_height=3 finalized_hash=0x16d348567091941cd8a351cdb6563a5df57a908596bcea29ae97c77e1e5638dc

=== NODE 2 (P2P 127.0.0.1:26666 | RPC 127.0.0.1:26667 | peer_98b1eb5970611e4244b11d242b188d25) ===
2026-12-24T22:26:26.117708Z  INFO kyrax_node::daemon: KYRAX real P2P node daemon started. node_id=kyrax-node-2 network=local-devnet chain_id=kyrax-local-devnet-0 p2p_listen=127.0.0.1:26666 rpc_listen=127.0.0.1:26667 peer_id=peer_98b1eb5970611e4244b11d242b188d25 validator_address=kyx1_8d64d3a1e75f87a5eebb3e98804186580292a0fb16386a3226bdd16648a024bb key_backend=DevnetFile watermark_height=0 watermark_round=0 restored_finalized_height=0 consensus_active=true consensus_status=RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE
2026-12-24T22:26:26.727854Z  INFO kyrax_node::daemon: Finalized block persisted with verified Commit QC. node_id=kyrax-node-2 finalized_height=1 finalized_hash=0xdf76bf6ed7a7930ae877c1c7da200cd90628dc01298804181cbd509f1d69d135
2026-12-24T22:26:27.065834Z  INFO kyrax_node::daemon: Finalized block persisted with verified Commit QC. node_id=kyrax-node-2 finalized_height=2 finalized_hash=0xf7aeb78b1a319ff1db081eea0fd7907b8cb8b17642aaf5c00581fcfe97c5d2a5
2026-12-24T22:26:27.382987Z  INFO kyrax_node::daemon: Finalized block persisted with verified Commit QC. node_id=kyrax-node-2 finalized_height=3 finalized_hash=0x16d348567091941cd8a351cdb6563a5df57a908596bcea29ae97c77e1e5638dc

=== NODE 3 (P2P 127.0.0.1:26676 | RPC 127.0.0.1:26677 | peer_772f727d31eae69ff491b634f2b574f0) ===
2026-12-24T22:26:26.121305Z  INFO kyrax_node::daemon: KYRAX real P2P node daemon started. node_id=kyrax-node-3 network=local-devnet chain_id=kyrax-local-devnet-0 p2p_listen=127.0.0.1:26676 rpc_listen=127.0.0.1:26677 peer_id=peer_772f727d31eae69ff491b634f2b574f0 validator_address=kyx1_e7686be738894fcd9d1681b28f9232f340bd385751b442d680c078281a094903 key_backend=DevnetFile watermark_height=0 watermark_round=0 restored_finalized_height=0 consensus_active=true consensus_status=RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE
2026-12-24T22:26:26.690734Z  INFO kyrax_node::daemon: Finalized block persisted with verified Commit QC. node_id=kyrax-node-3 finalized_height=1 finalized_hash=0xdf76bf6ed7a7930ae877c1c7da200cd90628dc01298804181cbd509f1d69d135
2026-12-24T22:26:27.029013Z  INFO kyrax_node::daemon: Finalized block persisted with verified Commit QC. node_id=kyrax-node-3 finalized_height=2 finalized_hash=0xf7aeb78b1a319ff1db081eea0fd7907b8cb8b17642aaf5c00581fcfe97c5d2a5
2026-12-24T22:26:27.385190Z  INFO kyrax_node::daemon: Finalized block persisted with verified Commit QC. node_id=kyrax-node-3 finalized_height=3 finalized_hash=0x16d348567091941cd8a351cdb6563a5df57a908596bcea29ae97c77e1e5638dc

=== NODE 4 (P2P 127.0.0.1:26686 | RPC 127.0.0.1:26687 | peer_9828e282b34be28eaf0c1d419fac4c54) ===
2026-12-24T22:26:26.114978Z  INFO kyrax_node::daemon: KYRAX real P2P node daemon started. node_id=kyrax-node-4 network=local-devnet chain_id=kyrax-local-devnet-0 p2p_listen=127.0.0.1:26686 rpc_listen=127.0.0.1:26687 peer_id=peer_9828e282b34be28eaf0c1d419fac4c54 validator_address=kyx1_8b03326e286b7026b3f425dbafbec0dbc72a152de06f5ce7baac85c4ae5a063b key_backend=DevnetFile watermark_height=0 watermark_round=0 restored_finalized_height=0 consensus_active=true consensus_status=RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE
2026-12-24T22:26:26.688903Z  INFO kyrax_node::daemon: Finalized block persisted with verified Commit QC. node_id=kyrax-node-4 finalized_height=1 finalized_hash=0xdf76bf6ed7a7930ae877c1c7da200cd90628dc01298804181cbd509f1d69d135
2026-12-24T22:26:27.029497Z  INFO kyrax_node::daemon: Finalized block persisted with verified Commit QC. node_id=kyrax-node-4 finalized_height=2 finalized_hash=0xf7aeb78b1a319ff1db081eea0fd7907b8cb8b17642aaf5c00581fcfe97c5d2a5
2026-12-24T22:26:27.383350Z  INFO kyrax_node::daemon: Finalized block persisted with verified Commit QC. node_id=kyrax-node-4 finalized_height=3 finalized_hash=0x16d348567091941cd8a351cdb6563a5df57a908596bcea29ae97c77e1e5638dc
```

---

## 5. Dört Node'da Aynı Blok Hash'i Doğrulaması

`./scripts/start-local-devnet.sh --smoke-test` doğrulamasında dört ayrı OS sürecinin aynı anda sonlandırdığı özdeş blok hash'leri:

| Yükseklik | `kyrax-node-1` | `kyrax-node-2` | `kyrax-node-3` | `kyrax-node-4` | Durum |
|---|---|---|---|---|---|
| **Height 1** | `0xdf76bf6ed7a7930ae877c1c7da200cd90628dc01298804181cbd509f1d69d135` | `0xdf76bf6ed7a7930ae877c1c7da200cd90628dc01298804181cbd509f1d69d135` | `0xdf76bf6ed7a7930ae877c1c7da200cd90628dc01298804181cbd509f1d69d135` | `0xdf76bf6ed7a7930ae877c1c7da200cd90628dc01298804181cbd509f1d69d135` | **ÖZDEŞ (4/4)** |
| **Height 2** | `0xf7aeb78b1a319ff1db081eea0fd7907b8cb8b17642aaf5c00581fcfe97c5d2a5` | `0xf7aeb78b1a319ff1db081eea0fd7907b8cb8b17642aaf5c00581fcfe97c5d2a5` | `0xf7aeb78b1a319ff1db081eea0fd7907b8cb8b17642aaf5c00581fcfe97c5d2a5` | `0xf7aeb78b1a319ff1db081eea0fd7907b8cb8b17642aaf5c00581fcfe97c5d2a5` | **ÖZDEŞ (4/4)** |
| **Height 3** | `0x16d348567091941cd8a351cdb6563a5df57a908596bcea29ae97c77e1e5638dc` | `0x16d348567091941cd8a351cdb6563a5df57a908596bcea29ae97c77e1e5638dc` | `0x16d348567091941cd8a351cdb6563a5df57a908596bcea29ae97c77e1e5638dc` | `0x16d348567091941cd8a351cdb6563a5df57a908596bcea29ae97c77e1e5638dc` | **ÖZDEŞ (4/4)** |

Ek olarak `real_multinode_devnet` içinde 2v2 ağ bölünmesi iyileştirildikten sonra dört node **Height 6** üzerinde `0x66af0eaa8be04b09be924a05b28b09ef2807a7a3454a6496213d198928158877` hash'inde uzlaşmıştır.

---

## 6. Tamamlanamayan / Ortam Nedeniyle Doğrulanamayan İşler

- **Docker ve Docker Compose Çalıştırması (`DOĞRULANAMADI — DOCKER YOK`):** Bu çalışma ortamında `docker` ve `docker compose` ikili dosyaları kurulu değildir (`command -v docker` boş döndü). Bu nedenle `docker compose --profile devnet up` veya multi-container Docker ağ izolasyonu bu ortamda çalıştırılmamıştır; ancak Docker yapılandırması güncellenmiş ve Linux alternatif çalıştırıcısı (`scripts/start-local-devnet.sh`) ile gerçek 4 OS süreci doğrulanmıştır.
- **`cargo-fuzz` Çalıştırması (`DOĞRULANAMADI — CARGO_FUZZ YOK`):** `cargo-fuzz` kurulu olmadığı için fuzz hedefleri koşturulamamıştır.
- **Doğrudan Shell Üzerinden GitHub `main` Push İşlemi (`ARAYÜZ İLE GÖNDERİM GEREKLİ`):** Çalışma alanında `.git` dizini ve GitHub kimlik bilgileri bulunmamaktadır; bu nedenle shell üzerinden `git commit` / `git push` çalıştırılmamış ve uydurma bir commit SHA üretilmemiştir. Değişiklikler AI Studio GitHub paneli (`main` dalına force-push olmadan) üzerinden gönderilmeye hazırdır.

---

## 7. Güvenlik Açıkları, Mimari Sınırlar ve Sonraki Geliştirme Adımları

1. **Tek Makine (`127.0.0.1`) vs Çoklu Sunucu (WAN):** Mevcut kanıtlar aynı Linux makinede 4 ayrı OS süreci üzerinden alındı; gerçek NAT/TLS/WAN gecikmesi altında farklı sunucular arası test henüz yapılmadı.
2. **HSM Zorunluluğu ve Üretim Anahtarı Yönetimi:** Şu an yalnızca `persistent-devnet` dosya anahtarı modu aktiftir; `production` modu gerçek PKCS#11 / HSM sağlayıcısı olmadan kasıtlı olarak başarısız olur (`RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`).
3. **Canlı İşlem Mempool / Yürütme Akışı:** P2P konsensüs döngüsü boş/sistem blok önerileri ve Commit QC senkronizasyonu için uçtan uca çalışmaktadır; RPC üzerinden canlı kullanıcı transfer işlemi gönderimi (`POST /api/v1/tx`) ve state root hesaplama akışı bir sonraki aşamada daemon döngüsüne entegre edilmelidir.
4. **Kalıcı Veritabanı (RocksDB / Redb):** Mevcut kalıcı depolama (`FileStorage`) devnet doğrulaması için güvenlidir ancak yüksek hacimli devnet/testnet aşamasında endüstriyel KV motoruna geçiş önerilir.
5. **Harici Güvenlik Denetimi ve Fuzzing:** BFT görünüm değişikliği (view-change) kenar durumları, liveness altında byzantine zamanlama saldırıları ve P2P DoS korumaları için sürekli `cargo-fuzz` + bağımsız güvenlik denetimi gereklidir.
