# KYRAX — Yerel Devnet Doğrulama Raporu

**Depo:** `https://github.com/aiveratech/Kyrax`  
**Durum:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`  
**Tarih:** 2026-12-24  
**Kriptografik Algoritmalar:** Değiştirilmedi (`sha2`, `ed25519-dalek`, `OsRng`, `snow 0.9` — `Noise_XX_25519_ChaChaPoly_SHA256`). Özel kripto üretilmedi.  
**Yayın / Canlı Ağ / Mainnet:** Yapılmadı (`Publish`, `Deploy`, `Mainnet` ve halka açık testnet başlatılmadı).

---

## 1. Ortam Değişkenleri Denetimi ve Doğrulaması

İlk taramada 5 hedef değişkenin **hiçbirinin** `kyrax-node` tarafından okunmadığı (`KYRAX_NETWORK` hiçbir yerde yoktu; yalnızca `KYRAX_CHAIN_ID` `server.ts:422` içinde kullanılıyordu) tespit edildi. Tüm değişkenler güvenli varsayılanlar ve fail-closed doğrulamayla `NodeConfig::apply_env_overrides` (`crates/kyrax-node/src/lib.rs`) ve `crates/kyrax-node/src/main.rs` içine bağlandı:

| Değişken | Önceki Durum | Güncel Kullanım (Dosya / Fonksiyon) | Beklenen Biçim | Varsayılan | Zorunlu mu? |
|---|---|---|---|---|---|
| `KYRAX_NETWORK` | **Kullanılmıyordu** (hiçbir dosyada yoktu; sadece `KYRAX_NETWORK_MODE` vardı) | `crates/kyrax-node/src/main.rs` (`main`), `src/lib.rs` (`NodeConfig::apply_env_overrides`), `docker-compose.yaml`, `.env.example` | `local-devnet` veya `simulated-devnet` (`mainnet`/`live`/`public-testnet` fail-closed reddedilir) | `local-devnet` | Hayır |
| `KYRAX_CHAIN_ID` | Sadece `server.ts:422` | `server.ts` (`/api/v1/network`), `crates/kyrax-node/src/main.rs`, `NodeConfig::apply_env_overrides`, `docker-compose.yaml`, `.env.example` | Boş olmayan `ChainId` dizgisi | `kyrax-local-devnet-0` | Hayır |
| `KYRAX_RPC_BIND` | Sadece `.env.example` ve `docker-compose.yaml` (kodda kullanılmıyordu) | `crates/kyrax-node/src/main.rs`, `NodeConfig::apply_env_overrides`, `docker-compose.yaml`, `.env.example` | Geçerli `SocketAddr` (`ip:port`) | `127.0.0.1:26657` | Hayır |
| `KYRAX_P2P_BIND` | Sadece `.env.example` ve `docker-compose.yaml` (kodda kullanılmıyordu) | `crates/kyrax-node/src/main.rs`, `NodeConfig::apply_env_overrides`, `docker-compose.yaml`, `.env.example` | Geçerli `SocketAddr` (`ip:port`) | `127.0.0.1:26656` (Docker içinde `0.0.0.0:26656`) | Hayır |
| `KYRAX_LOG_LEVEL` | Sadece `.env.example` ve `docker-compose.yaml` (`val-1` only) | `crates/kyrax-node/src/main.rs` (`parse_tracing_level`), `NodeConfig::apply_env_overrides`, `docker-compose.yaml` (4 node), `.env.example` | `trace` \| `debug` \| `info` \| `warn` \| `error` | `info` | Hayır |
| `KYRAX_BOOTSTRAP_PEERS` (ek) | Sadece `docker-compose.yaml` (`val-2..4`) | `crates/kyrax-node/src/main.rs`, `NodeConfig::apply_env_overrides`, `docker-compose.yaml` | Virgülle ayrılmış `host:port` listesi | *(boş)* | Hayır |

**Not:** `KYRAX_NETWORK_MODE="simulated-devnet"` `.env.example` ve `docker-compose.yaml` içinde web portalı uyumluluğu için korunmuştur; gerçek özel anahtar, seed veya kişisel erişim token'ı istenmez.

---

## 2. Dört Bağımsız Node Çalışma Durumu ve Gerçek TCP Bağlantı Testleri

### A) Docker Compose (4 Konteyner)
`docker-compose.yaml` dosyası 4 ayrı servis (`kyrax-validator-1..4`), ayrı kalıcı hacimler (`val-1-data..val-4-data`), ayrı keystore (`KYRAX_KEY_FILE=/data/validator.key`), ayrı P2P/RPC/Metrics port eşleştirmeleri (`26656/26657/9101`, `26666/26667/9102`, `26676/26677/9103`, `26686/26687/9104`), `KYRAX_NETWORK=local-devnet`, `KYRAX_LOG_LEVEL=info` ve `KYRAX_BOOTSTRAP_PEERS` ile güncellendi.  
- **Docker koşum durumu:** **Çalıştırılmadı** (`docker=MISSING` — bu ortamda Docker daemon kurulu değildir).

### B) Gerçek TCP + Noise XX 4-Node Entegrasyon Testi (`crates/kyrax-node/tests/four_node_devnet.rs`)
Docker kurulu olmadığı için aynı izolasyon modeli gerçek `127.0.0.1:0` TCP soketleri ve `Noise_XX_25519_ChaChaPoly_SHA256` karşılıklı kimlik doğrulamalı bağlantılarla çalıştırıldı ve **geçti**:
- 4 ayrı veri dizini (`data_dir/val-1..4`)
- 4 ayrı `0o600` `FileKeyManager` validator anahtarı (`validator.key`)
- 4 ayrı `AtomicFileStorage` ve `SigningWatermark` (`node_state.stg`)
- 4 ayrı Curve25519 Noise XX statik anahtarı ve türetilmiş `PeerId`
- 4 ayrı P2P TCP portu ve 4 ayrı RPC portu (benzersizlik testle doğrulandı)

---

## 3. Konsensüs ve Saldırı Testi Sonuçları

Tümü `crates/kyrax-node/tests/four_node_devnet.rs` içinde gerçek Noise XX TCP bağlantıları üzerinden çalıştırıldı (**12.74s — GEÇTİ**):

| # | Senaryo | Doğrulanan Davranış | Sonuç |
|---|---|---|---|
| 1 | 4 node'un blok üzerinde anlaşması | `Prepare -> PreCommit -> Commit` oyları gerçek Noise TCP ile taşındı; 4/4 node aynı `finalized_hash` değerine ulaştı (`height=1`). | **GEÇTİ** |
| 2 | Bir node'un kapanıp yeniden katılması | `val-4` kapatıldı ve aynı dizinden yeniden başlatıldı; aynı validator adresi, aynı `PeerId` ve `SigningWatermark(1, 0, Commit)` geri yüklendi. | **GEÇTİ** |
| 3 | Bir node'un ağ bağlantısının kesilmesi | `val-4` çevrimdışıyken kalan 3/4 node (`power=3 >= threshold=3`) `height=2` bloğunu kesinleştirdi; ardından `Commit` QC gerçek TCP ile `val-4`'e iletilip doğrulandı. | **GEÇTİ** |
| 4 | İki farklı ağ grubu (2 vs 2 partition) | Grup A (`val-1, val-2` → `block_3a`) ve Grup B (`val-3, val-4` → `block_3b`) izole kaldı; iki grup da `locked_hash == None`, `finalized_hash == None` (çatal yok). | **GEÇTİ** |
| 5 | Ağ birleştiğinde güvenli toparlanma | Partition iyileşmesi sonrası `round 1`'e geçildi, `SignedNewView` doğrulandı ve her iki taraf tek kanonik `block_3a` üzerinde finalize oldu. | **GEÇTİ** |
| 6 | Çift imza girişimi | Restart sonrası çelişkili hash imzalama `DoubleSignPrevented` ile engellendi; ağda gelen çelişkili imzalı oy `EquivocationEvidence` üretti ve oy sayımından (`vote_power_for == 0`) düşürüldü. | **GEÇTİ** |
| 7 | Eski tur mesajlarının reddedilmesi | Eski tur oyu `FutureMessageBuffer::push` tarafından `StaleMessage` ile; eski `Prepare` QC `advance_round` tarafından `StaleQuorumCertificate` ile reddedildi. | **GEÇTİ** |
| 8 | Hatalı ve imzasız mesajların reddedilmesi | Sıfır/aşırı uzun çerçeve başlığı (`decode_frame_header`), kesik `bincode` verisi, bozulmuş imzalı oy (`InvalidConsensusMessage`), yetkisiz validator (`UnauthorizedValidator`) ve yanlış `chain_id` (`ChainIdMismatch` — gerçek Noise TCP handshake) reddedildi. | **GEÇTİ** |

**Başarısız senaryo:** Bu ortamda çalıştırılan testler arasında **0 başarısız senaryo** bulunmaktadır.

---

## 4. Güvenlik Açıkları ve Dikkat Edilmesi Gerekenler

- **Yüksek / Mimari Eksiklik (Açık):** `kyrax-node` ikilisi (`src/main.rs`) şu anda yapılandırma/watermark kurtarma ve isteğe bağlı salt-okunur Prometheus `/metrics` sunucusu çalıştırır; sürekli çalışan P2P olay döngüsü (gossip + otomatik `ViewChange` + RPC HTTP/JSON-RPC sunucusu) henüz ikiliye bağlanmamıştır (çoklu node TCP testi `four_node_devnet.rs` içinde yürütülmektedir).
- **Orta / Operasyonel:** `p2p_static.key` (Noise statik anahtarı) henüz `kyrax-node` diskinde kalıcı olarak saklanmamaktadır; konteyner restartlarında `PeerId` sürekliliği için eklenmelidir.
- **Bilinen Sınırlamalar:** Gerçek donanım HSM/KMS sürücüsü, RocksDB/redb, Kademlia peer discovery, NAT geçişi ve bağımsız üçüncü taraf konsensüs/kripto denetimi eksiktir.
- **Durum:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`.

---

## 5. Portal Düzenlemesi (`SIMULATED` vs `LIVE`)

- `server.ts`: `/api/v1/network` yanıtına `networkMode: process.env.KYRAX_NETWORK || 'local-devnet'` ve `connectionState: 'SIMULATED_NO_LIVE_NODE'` eklendi; tüm uç noktalar `dataSource: "SIMULATED"`, `isLiveBlockchain: false` ve `/api/v1/health` içinde `rustNodeConnected: false` olarak korunuyor.
- `src/types/kyrax.ts`: `NetworkOverview` tipine `networkMode?` ve `connectionState?: 'SIMULATED_NO_LIVE_NODE'` eklendi.
- `src/App.tsx`: Üst bara `SIMULATED · Canlı Node Yok` göstergesi eklendi; alt bilgi `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE · Canlı Node Bağlı Değil · Tüm portal verileri SIMULATED moddadır.` olarak güncellendi.
- `src/components/DevnetMonitorView.tsx`: Üst başlık `SIMULATED · Canlı Node / Docker Bağlı Değil (LIVE değildir)` olarak netleştirildi; `four_node_devnet.rs` ile tarayıcı simülasyonu açıkça ayrıldı.

---

## 6. Çalıştırılan Kontroller ve Gerçek Çıktılar

| Kontrol | Sonuç | Çıktı Özeti |
|---|---|---|
| `cargo fmt --all -- --check` | **GEÇTİ** | `FMT_EXIT=0` |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | **GEÇTİ** | `CLIPPY_EXIT=0` (yalnızca bilgilendirici unused Cargo manifest uyarıları) |
| `cargo test --workspace --all-features` | **GEÇTİ** | **59 passed; 0 failed; 0 ignored** (`kyrax-consensus`: 19, `kyrax-core`: 2, `kyrax-cryptography`: 4, `kyrax-execution`: 4, `kyrax-ledger`: 3, `kyrax-network`: 6, `kyrax-node` lib: 4, `end_to_end`: 1, `four_node_devnet`: 1 [12.74s], `restart_safety`: 3, `kyrax-storage`: 3, `kyrax-types`: 3, `kyrax-validator`: 6) |
| `cargo build --workspace --release` | **GEÇTİ** | `RELEASE_EXIT=0` |
| Release smoke test (`local-devnet`, `persistent-devnet`) | **GEÇTİ** | `OK_EXIT=0`, `validator.key` modu `600`, `is_live_network=false` |
| Release smoke test (`KYRAX_NETWORK=mainnet`) | **GEÇTİ** | `MAINNET_EXIT=1` (fail-closed reddedildi) |
| Release smoke test (hatalı `KYRAX_P2P_BIND`) | **GEÇTİ** | `BAD_P2P_EXIT=1` (fail-closed reddedildi) |
| Release smoke test (hatalı `KYRAX_LOG_LEVEL`) | **GEÇTİ** | `BAD_LOG_EXIT=1` (fail-closed reddedildi) |
| `compile_applet` / `lint_applet` | **GEÇTİ** | Build ve `tsc --noEmit` başarılı (bu raporla aynı turda doğrulandı) |

### Çalıştırılamayan Testler (Dürüstlük Kaydı)
- **Docker Compose 4-konteyner testi:** `docker=MISSING` (ortamda Docker daemon kurulu değil).
- **`cargo-fuzz` hedefleri (`fuzz/`):** `cargo-fuzz=MISSING` (ortamda `cargo-fuzz` kurulu değil).
- **Çok sunuculu WAN / gerçek ağ bölünmesi testi:** Bu izole tek makine ortamında çalıştırılamadı.
- **`git push origin main`, commit SHA ve GitHub Actions bağlantısı:** `git=FOUND`, ancak bu çalışma alanında `.git` dizini bulunmadığı için doğrudan push / commit SHA / CI doğrulaması yapılmadı.

---

## 7. Tamamlanan ve Açık Kalan İşler

### Tamamlanan
- 5 ortam değişkeninin kod denetimi, `.env.example` ve `docker-compose.yaml` güncellemeleri, `kyrax-node` içine fail-closed doğrulama entegrasyonu.
- 4 bağımsız node'un gerçek Noise XX TCP soketleri üzerinden 8 konsensüs/saldırı senaryosunu doğrulayan `four_node_devnet.rs` entegrasyon testi.
- Portalda `SIMULATED` vs `LIVE` ayrımının güçlendirilmesi.
- `fmt`, `clippy`, `test` (59/59), `release build`, CLI smoke testleri ve web build/lint doğrulamaları.

### Açık Kalan
- `kyrax-node` `main.rs` içine sürekli çalışan Noise TCP peer event-loop, kalıcı `p2p_static.key` ve JSON-RPC sunucusu entegrasyonu.
- Docker kurulu ortamda 4 konteynerli `docker compose --profile devnet up` + restart/partition doğrulaması.
- Nightly toolchain + `cargo-fuzz` ile 4 fuzz hedefinin koşumu.
- Harici HSM/KMS sürücüsü, RocksDB/redb ve bağımsız güvenlik denetimi.
