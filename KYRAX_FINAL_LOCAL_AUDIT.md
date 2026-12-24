# KYRAX — SON DOĞRULAMA VE YEREL DEVNET DENETİM RAPORU (`KYRAX_FINAL_LOCAL_AUDIT.md`)

**Depo:** `https://github.com/aiveratech/Kyrax`  
**Proje Durumu:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`  
**Tarih:** 2026-12-24  
**Denetim Kapsamı:** Kod dosyaları değiştirilmeden `KYRAX_LOCAL_DEVNET_VALIDATION.md`, `KYRAX_CONSENSUS_SECURITY_AUDIT.md`, `crates/*`, `docker-compose.yaml`, `Dockerfile`, `devnet/*`, `scripts/*`, `fuzz/*` ve `server.ts` üzerinde canlı test yürütmesi + statik kaynak kod çapraz denetimi.  
**Kısıt Uyumu:** Publish, Deploy, Mainnet işlemi ve GitHub push yapılmadı; hiçbir kaynak kod dosyası değiştirilmedi; gerçek gizli anahtar, seed veya token üretilmedi/istenmedi.

---

## 1. Yönetici Özeti ve Doğrulama Etiketleri

Bu denetimde her bulgu için yalnızca şu durum etiketleri kullanılmıştır: **`DOĞRULANDI`**, **`KISMEN DOĞRULANDI`**, **`DOĞRULANAMADI`**, **`BAŞARISIZ`**.

| Alan | Başlık | Durum | Kısa Gerekçe |
|---|---|---|---|
| Derleme & Testler | Rust workspace fmt, clippy, unit/integration testleri (59/59) ve release build | **DOĞRULANDI** | Bu ortamda yeniden çalıştırıldı ve tümü hata vermeden geçti. |
| Web Portalı | `npm run lint` (`tsc --noEmit`) ve `npm run build` (`vite build`) | **DOĞRULANDI** | Bu ortamda yeniden çalıştırıldı (`built in 588ms`); portal simülasyon modundadır (`rustNodeConnected: false`). |
| 4-Node TCP (Test Koşumu) | `four_node_devnet.rs` içinde 4 `DevnetNode` ile gerçek Noise XX `127.0.0.1` TCP testi | **KISMEN DOĞRULANDI** | Test (`1 passed`, `12.91s`–`12.93s`) gerçek `127.0.0.1` TCP + Noise XX soketleriyle geçti; **ancak** test içi bir Rust koşumudur; `SignedNewView`, `FutureMessageBuffer` ve `forged`/`unauth` testleri bellek içidir ve `kyrax-node` ikilisi (`main.rs`) P2P döngüsü çalıştırmaz. |
| 4-Node Çalışan İkili (`main.rs`) | 4 bağımsız `kyrax-node` OS sürecinin P2P/RPC bağlayıp uzlaşı kurması | **BAŞARISIZ** | `crates/kyrax-node/src/main.rs` yalnızca konfigürasyon doğrular, `AtomicFileStorage`/`FileKeyManager` açar ve isteğe bağlı `/metrics` sunar; `KYRAX_P2P_BIND`/`KYRAX_RPC_BIND` sokete bağlanmaz ve `KYRAX_BOOTSTRAP_PEERS`'a bağlanmaz. |
| Docker Compose Devnet | `docker-compose.yaml` + `Dockerfile` ile 4 konteynerin ayağa kalkması ve ağ bölünmesi | **DOĞRULANAMADI** | Ortamda `docker` ve `docker compose` kurulu değildir; ayrıca `main.rs` P2P döngüsü olmadan konteynerler arası uzlaşı oluşmayacaktır. |
| Fuzzing (`cargo-fuzz`) | 4 libFuzzer hedefinin (`fuzz/*`) yürütülmesi | **DOĞRULANAMADI** | Ortamda `cargo-fuzz` ve Nightly Rust toolchain kurulu değildir. |
| Konsensüs: İmza Doğrulaması | `SignedConsensusVote` domain separation, `chain_id`, `derive_address`, Ed25519 | **DOĞRULANDI** | Kütüphane ve testlerde zorunlu ve aktif (`KYRAX-AUD-001`, `KYRAX-AUD-007`). |
| Konsensüs: Faz Sıralaması | `Prepare → PreCommit → Commit` sıralı geçişleri ve quorum şartı | **DOĞRULANDI** | `ConsensusRoundState::record_vote` içinde sıkı biçimde zorunlu (`KYRAX-AUD-002`, `KYRAX-AUD-005`). |
| Konsensüs: Kilit Mekanizması | Turlar arası `locked_hash`/`locked_round`/`locked_qc` ve `ViewChange`/`NewView` | **KISMEN DOĞRULANDI** | Kütüphane durum makinesi ve testleri geçti; ancak `NetworkMessage` içinde `ViewChange`/`NewView` yok, canlı olay döngüsüne bağlı değil ve resmi ispat yok. |
| Konsensüs: Çift İmza & Equivocation | `SigningWatermark`, `EquivocationEvidence::verify`, tekilleştirme ve sayımdan düşme | **DOĞRULANDI** | Aynı `(height, round, phase)` içi çift oy ve restart sonrası çift imza engelleniyor; oylar sayımdan düşülüyor (`KYRAX-AUD-008`). |
| Konsensüs: Eski Tur Mesajları | `WrongHeightOrRound`, `StaleQuorumCertificate`, `StaleMessage`, `RollbackAttempt` | **DOĞRULANDI** | Durum makinesi, `FutureMessageBuffer`, `advance_round` ve `SigningWatermark` katmanlarında reddediliyor. |
| Kalıcı İmza & Restart Güvenliği | `FileKeyManager` (`0o600`), `AtomicFileStorage`, write-before-sign watermark | **KISMEN DOĞRULANDI** | Yerel dosya anahtarı ve watermark tam doğrulandı; ancak `HeightConsensusState` `main.rs`'e otomatik yazılmıyor ve gerçek HSM/KMS sürücüsü yok. |

---

## 2. `KYRAX_LOCAL_DEVNET_VALIDATION.md` Rapor Denetimi

`KYRAX_LOCAL_DEVNET_VALIDATION.md` dosyasındaki tüm iddialar, mevcut kaynak kod ve bu denetim turunda yeniden çalıştırılan komut çıktılarıyla karşılaştırılmıştır:

### 2.1. Doğrulanan İddialar (`DOĞRULANDI`)
- **Workspace Test Paketi:** `cargo test --workspace --all-features` canlı çalıştırıldı → **59 passed; 0 failed; 0 ignored** (rapordaki sayı birebir tutarlı: `kyrax-consensus`: 19, `kyrax-core`: 2, `kyrax-cryptography`: 4, `kyrax-execution`: 4, `kyrax-ledger`: 3, `kyrax-network`: 6, `kyrax-node` lib: 4, `end_to_end`: 1, `four_node_devnet`: 1, `restart_safety`: 3, `kyrax-storage`: 3, `kyrax-types`: 3, `kyrax-validator`: 6). **Durum: `DOĞRULANDI`**
- **Kalite ve Derleme Kontrolleri:** `./scripts/verify-workspace.sh` (`VERIFY_SCRIPT_EXIT=0`), `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo build --workspace --release` (`39.86s`), `npm run lint` (`tsc --noEmit`) ve `npm run build` (`vite build`, `588ms`) bu ortamda geçti. **Durum: `DOĞRULANDI`**
- **Ortam Değişkeni Doğrulama (6 + 6 Değişken):** `KYRAX_LOCAL_DEVNET_VALIDATION.md` Bölüm 2'deki 6 değişken (`KYRAX_NETWORK`, `KYRAX_CHAIN_ID`, `KYRAX_RPC_BIND`, `KYRAX_P2P_BIND`, `KYRAX_LOG_LEVEL`, `KYRAX_BOOTSTRAP_PEERS`) gerçekten `crates/kyrax-node/src/main.rs` (`38–97`) ve `NodeConfig::apply_env_overrides` (`crates/kyrax-node/src/lib.rs:84–163`) tarafından okunup doğrulanmaktadır. **Durum: `DOĞRULANDI`** *(Ancak `KYRAX_RPC_BIND` ve `KYRAX_P2P_BIND` değerlerinin `main.rs` içinde yalnızca doğrulandığı, canlı sokete bağlanmadığı kritik bir ek bulgudur; bkz. Bölüm 2.2.)*
- **Eksik Bağımlılık Beyanları:** Ortamda `docker`, `docker compose`, `cargo-fuzz` ve `.git` dizininin bulunmadığı doğrudan doğrulandı (`which docker cargo-fuzz`, `test -d .git` → `NO_GIT_DIR`). Rapor bu araçların çalıştırılmadığını dürüstçe belirtmiştir. **Durum: `DOĞRULANDI`**

### 2.2. Eksik / Kısmen Doğrulanan / Yanlış Yorumlanabilecek İddialar
1. **`four_node_devnet.rs` Gerçek TCP Kapsamı (`KISMEN DOĞRULANDI`):**  
   `KYRAX_LOCAL_DEVNET_VALIDATION.md` Bölüm 3'teki tablo tüm 8 senaryoyu tek blok hâlinde "Gerçek 4-Node TCP ve Konsensüs Sonuçları" başlığı altında sunmaktadır. Kaynak kod (`crates/kyrax-node/tests/four_node_devnet.rs`) incelendiğinde:
   - **Gerçek Noise XX TCP soketleri kullanılan kısımlar (`DOĞRULANDI`):** Senaryo 1 (4 node oy aktarımı, satır `262–264`), Senaryo 2 (`DevnetNode::restart` ile key/watermark/PeerId korunumu, satır `278–288`), Senaryo 3 (3/4 oylama + `Commit` `QuorumCertificate` TCP aktarımı, satır `315–345`), Senaryo 4 (2 vs 2 partition oyları, satır `364–369`), Senaryo 5'in `round 1` oylaması (satır `428–438`) ve Senaryo 8'deki yanlış `chain_id` Noise handshake reddi (satır `592–605`). *(Ayrıca `crates/kyrax-network/src/transport.rs:619–721` kendi birim testinde loopback TCP üzerinden replay, rate-limit ve sahte oy testini koşmaktadır.)*
   - **TCP yerine yalnızca bellek içi çağrılarla test edilen kısımlar (`KISMEN DOĞRULANDI`):** Senaryo 5'te `SignedNewView::build_and_sign` satır `382–417` içinde **sentetik `vc_keys` ile bellek içi** test edilmiştir (`NetworkMessage` enum'ında `crates/kyrax-network/src/lib.rs:29–48` `ViewChange`/`NewView` varyantı yoktur ve `group_a_state`/`group_b_state` `apply_new_view` ile değil doğrudan `advance_round(1, None, &model)` ile ilerletilmiştir). Senaryo 6b (`eq_state`, satır `446–487`), Senaryo 7 (`future_buf` ve `lock_state`, satır `492–543`) ve Senaryo 8'in çerçeve başlığı / kesik `bincode` / `forged` / `unauth` adımları (satır `548–590`) TCP soketi üzerinden değil doğrudan bellek içi nesneler üzerinde çağrılmıştır.
2. **`kyrax-node` İkilisinin (`main.rs`) Gerçek Ağ Çalıştırmaması (`BAŞARISIZ`):**  
   `cargo clippy` çıktısı `crates/kyrax-node/Cargo.toml:20` üzerinde açıkça **`warning: unused dependency kyrax-network`** uyarısı vermektedir (`kyrax-ledger` ve `kyrax-core` için de benzer unused dependency uyarıları vardır). Bunun nedeni `crates/kyrax-node/src/main.rs:99–141` ikilisinin:
   - `KYRAX_P2P_BIND` üzerinde `NoiseTcpListener::bind` çağırmaması,
   - `KYRAX_BOOTSTRAP_PEERS` adreslerine `dial_noise_tcp` yapmaması,
   - `KYRAX_RPC_BIND` üzerinde RPC sunucusu açmaması,
   - `HeightConsensusState` ve `RoundTimeoutDriver` olay döngüsü çalıştırmamasıdır.  
   `main.rs` yalnızca `bootstrap_node` çağırıp durumu loglar ve `KYRAX_SERVE_METRICS=1` ise salt-okunur statik `/metrics` yanıtı döner. Dolayısıyla 4 bağımsız `kyrax-node` sürecinin kendi başına blok üzerinde uzlaşması henüz mümkün değildir (`KYRAX_LOCAL_DEVNET_VALIDATION.md` Bölüm 6 Madde 1 bunu açıkça kalan iş olarak listelemiştir; ancak Bölüm 3'te test koşumu ile gerçek node ikilisi ayrımı yeterince keskin çizilmemiştir).
3. **`KYRAX_LOCAL_DEVNET_VALIDATION.md` Bölüm 2 Kapsam Eksikliği (`KISMEN DOĞRULANDI`):**  
   Bölüm 2 tablosu yalnızca 6 ortam değişkenini belgelemektedir; `main.rs` tarafından fiilen okunan `KYRAX_NODE_ID`, `KYRAX_DATA_DIR`, `KYRAX_KEY_FILE`, `KYRAX_VALIDATOR_MODE`, `KYRAX_METRICS_BIND` ve `KYRAX_SERVE_METRICS` Bölüm 2 tablosunda yer almamıştır (bu değişkenler daha sonra oluşturulan `KYRAX_ENV_CONFIG_REPORT.md` ve `devnet/.env.node1..4.example` dosyalarında tamamlanmıştır).

---

## 3. Dört Node Testi — Gerçek, Hazırlık ve Doğrulanamayan Katman Ayrımı

### 3.1. Gerçekten Çalıştırılmış Testler (`DOĞRULANDI`)
- **`cargo test -p kyrax-node --test four_node_devnet -- --nocapture`** (`1 passed; 0 failed; finished in 12.91s` / `12.93s`):  
  Aynı Rust test süreci içinde 4 `DevnetNode` örneği; 4 benzersiz geçici `data_dir`, 4 benzersiz `0o600` `validator.key` (`FileKeyManager`), 4 benzersiz `node_state.stg` (`AtomicFileStorage` + `SigningWatermark`), 4 benzersiz Curve25519 `PeerId` ve 4 gerçek `127.0.0.1:0` `NoiseTcpListener` soketiyle çalıştırılmıştır. `Prepare -> PreCommit -> Commit` oyları ve `Commit` QC gerçek Noise XX şifreli TCP üzerinden alınıp verilmiştir.
- **`cargo test --workspace --all-features`** (`59 passed; 0 failed; 0 ignored`):  
  Kriptografi (`ed25519-dalek`, `sha2`, `SigVisitor`), konsensüs (`sim.rs`, `view_change.rs`, `HeightConsensusState`), ağ (`NoiseTcpListener`, `dial_noise_tcp`, `ReplayCache`, `PeerRateLimiter`, `FutureMessageBuffer`), depolama (`AtomicFileStorage`) ve node yeniden başlatma (`restart_safety.rs`) birim ve entegrasyon testleri gerçek çalıştırmayla geçti.
- **Statik & Build Kontrolleri:** `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo build --release`, `npm run lint`, `npm run build` ve `./scripts/verify-workspace.sh` geçti.

### 3.2. Sadece Yapılandırması / Arayüzü Hazırlanmış Özellikler (`KISMEN DOĞRULANDI`)
- **`docker-compose.yaml`, `Dockerfile`, `scripts/start-devnet.sh`, `devnet/.env.node1..4.example`, `devnet/genesis.example.json`:** Şablonlar ve konteyner topolojisi hazırdır; ancak `main.rs` henüz `genesis.example.json` dosyasını okumaz ve canlı P2P/RPC döngüsü çalıştırmaz.
- **`fuzz/` Crate'i (4 Hedef):** `fuzz_signature`, `fuzz_vote_deserialize`, `fuzz_qc_verify`, `fuzz_frame_header` kaynak dosyaları yazılmıştır; henüz yürütülmemiştir.
- **HSM/KMS Arayüzü (`HsmProvider`, `ExternalHsmKeyManager`):** Soyut arayüz ve üretim fail-closed koruması vardır; gerçek bulut/donanım HSM sürücüsü yoktur (yalnızca `StubHsm` test mock'u vardır).
- **Web Portalı (`server.ts` + React SPA):** Canlı Rust düğümüne bağlı değildir (`rustNodeConnected: false`); deterministik simülasyon verisi gösterir.

### 3.3. Docker / Araç Eksikliği Nedeniyle Doğrulanamayan Özellikler (`DOĞRULANAMADI`)
- **Docker Compose 4-Konteyner Koşumu:** Ortamda `docker` ve `docker compose` kurulu değildir; imaj derlemesi, konteyner başlatma, `/data` kalıcı hacim restart davranışı, `curl 127.0.0.1:9101..9104/metrics` ve `docker network disconnect/connect` senaryoları **çalıştırılamamıştır ve doğrulanamamıştır**.
- **Nightly `cargo-fuzz` Koşumu:** Ortamda `cargo-fuzz` / nightly Rust olmadığı için 4 libFuzzer hedefi **çalıştırılamamıştır**.
- **Çok Sunuculu WAN / NAT / Peer Discovery:** Kademlia peer discovery, NAT geçişi ve gerçek internet/LAN koşullarında çoklu makine testi mevcut değildir (**`DOĞRULANAMADI`**).

---

## 4. Konsensüs Güvenliği — Önceki Denetim Bulgularının Kontrolü

Önceki `KYRAX_CONSENSUS_SECURITY_AUDIT.md` bulguları mevcut kodla birebir karşılaştırılmıştır:

| Güvenlik Başlığı | İlgili Kod & Kanıt | Durum | Teknik Değerlendirme |
|---|---|---|---|
| **1. İmza Doğrulaması** (`AUD-001`, `AUD-007`) | `crates/kyrax-consensus/src/lib.rs:69–124`, `310`, `477`; `crates/kyrax-network/src/lib.rs:168`; `crates/kyrax-cryptography/src/lib.rs:70–113` | **DOĞRULANDI** | `SignedConsensusVote` `chain_id`, `KYRAX_CONSENSUS_VOTE_V1` domain separation, `derive_address() == voter` ve Ed25519 imzasını zorunlu kılar; `DigitalSignature` sabit 64-bayt `SigVisitor` ile deserialize edilir. `record_vote`, `QuorumCertificate::verify` ve `FutureMessageBuffer::push` içinde atlanamaz biçimde doğrulanır. |
| **2. Prepare / PreCommit / Commit Sıralaması** (`AUD-002`, `AUD-005`, `AUD-010`) | `crates/kyrax-consensus/src/lib.rs:335–394`, `864–974` | **DOĞRULANDI** | `Prepare` quorum olmadan `PreCommit` (`PrematureVotePhase`), `PreCommit` quorum olmadan `Commit` (`PrematureVotePhase`) reddedilir; `locked_hash`, `precommitted_hash`, `finalized_hash` sıralı eşitlik değişmezleriyle korunur. |
| **3. Validator Kilit Mekanizması** (`AUD-006`) | `crates/kyrax-consensus/src/lib.rs:508–626`; `crates/kyrax-consensus/src/view_change.rs:22–322`; `crates/kyrax-network/src/lib.rs:29–48` | **KISMEN DOĞRULANDI** | `HeightConsensusState` ve `view_change.rs` içinde `locked_hash`/`locked_round`/`locked_qc` turlar arası taşınır; kilit yalnızca daha yüksek turda doğrulanmış `Prepare` QC (`qc.round > locked_round`) ile değiştirilir; kötü niyetli önerici ve gizli kilit testleri geçer. **Ancak:** `NetworkMessage` içine `ViewChange`/`NewView` eklenmemiştir, `main.rs` olay döngüsüne bağlı değildir ve resmi güvenlik ispatı yoktur. |
| **4. Çift İmza ve Equivocation** (`AUD-004`, `AUD-008`, `AUD-009`) | `crates/kyrax-consensus/src/lib.rs:128–226`, `320–333`, `399–417`; `crates/kyrax-validator/src/lib.rs:45–68`, `215–229` | **DOĞRULANDI** | Aynı `(height, round, phase)` için çakışan imzalı oylar `EquivocationDetected` üretir, `(VotePhase, Address)` anahtarlı `BTreeMap` içinde tekilleştirilir ve kanıtı bulunan oy verenin oyu `vote_power_for` / `build_quorum_certificate` sayımından çıkarılır (`0` güç). `QuorumModel` `u128` taşmasız eşik hesaplar; `SigningWatermark` imzalama öncesi çift imzayı engeller. *(Not: Çakışmalı oy farklı turlar arasındaysa `WrongHeightOrRound` ile düşürülür ve protokol düzeyinde otomatik slashing cezası henüz yoktur.)* |
| **5. Eski Tur Mesajları** (`AUD-006`, `AUD-011`) | `crates/kyrax-consensus/src/lib.rs:313–315`, `541–543`, `599–611`; `crates/kyrax-network/src/lib.rs:176–178`; `crates/kyrax-validator/src/lib.rs:52–61` | **DOĞRULANDI** | Eski `height`/`round` oyları `WrongHeightOrRound`, eski `QC`'ler `StaleQuorumCertificate`, gelecek tamponuna gelen eski/mevcut oylar `StaleMessage`, validator imzasında geri dönüş `RollbackAttempt`/`PhaseRollbackAttempt` ile reddedilir. |
| **6. Node Yeniden Başladığında İmza Kayıtlarının Korunması** (`AUD-003`) | `crates/kyrax-node/src/lib.rs:180–226`; `crates/kyrax-validator/src/lib.rs:70–95`, `215–229`; `crates/kyrax-validator/src/key_manager.rs`; `crates/kyrax-node/tests/restart_safety.rs` | **KISMEN DOĞRULANDI** | `bootstrap_node` `AtomicFileStorage` (`node_state.stg`) ve `FileKeyManager` (`KYXKEY01`, SHA-256 checksum, `0o600`, atomik yazma) yükler; `safe_sign_vote_persistent` imzalamadan **önce** watermark'ı diske yazar ve I/O hatasında imzalamadan durur; üretim modu HSM olmadan ve kanıtlanmamış konsensüste fail-closed reddedilir. **Ancak:** `HeightConsensusState` (`locked_hash`/`locked_qc`) `main.rs` içinde otomatik diske kaydedilip geri yüklenmemektedir ve gerçek donanım HSM/KMS ile RocksDB/redb henüz yoktur. |

---

## 5. KYRAX Mevcut Teknik Seviyesi, Eksikler ve Sonraki Geliştirme Aşaması

### 5.1. Mevcut Teknik Seviye
KYRAX şu anda **`RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`** etiketini koruyan, çekirdek kriptografik ve durum-makinesi güvenlik açıkları (`AUD-001`..`AUD-012` kritik/yüksek kod hataları) kütüphane katmanında büyük ölçüde giderilmiş, **loopback test koşumunda 4 düğüm + Noise XX TCP ile doğrulanabilen bir araştırma prototipidir**. Ancak çalışan `kyrax-node` ikilisi henüz canlı bir P2P/konsensüs düğüm daemon'u değildir.

### 5.2. Kalan Kritik Eksikler
1. **Çalışan Node Olay Döngüsü Yok (`crates/kyrax-node/src/main.rs`):** `KYRAX_P2P_BIND`, `KYRAX_RPC_BIND`, `KYRAX_BOOTSTRAP_PEERS`, `NoiseTcpListener`, `PeerRateLimiter`, `FutureMessageBuffer`, `HeightConsensusState`, `RoundTimeoutDriver` ve `genesis.example.json` yükleyicisi `main.rs` içinde sürekli çalışan bir asenkron motor olarak birbirine bağlanmamıştır.
2. **Ağ Mesajlarında `ViewChange` / `NewView` ve Blok Senkronizasyonu Eksik:** `crates/kyrax-network/src/lib.rs` içindeki `NetworkMessage` henüz `SignedViewChange`, `SignedNewView` ve gerçek blok gövdesi/QC senkronizasyon yanıtlarını taşımamaktadır.
3. **Kalıcı `HeightConsensusState` ve Noise Anahtar Yönetimi:** `SigningWatermark` kalıcıdır; ancak `HeightConsensusState` anlık görüntülerinin (`to_bytes`/`from_bytes`) ve Noise statik anahtarının (`p2p_static.key`) `kyrax-node` açılış/kapanış akışına entegre edilmesi gerekmektedir.
4. **Çalıştırılamayan Dış Doğrulamalar:** Docker Compose 4-konteyner koşumu, Nightly `cargo-fuzz` uzun süreli fuzzing testleri, çok sunuculu WAN testi, gerçek HSM/KMS sürücüsü (PKCS#11 / KMS), yüksek hacimli kalıcı depolama (RocksDB / redb) ve bağımsız dış güvenlik denetimi henüz eksiktir.

### 5.3. Bir Sonraki Geliştirme Aşaması (Önerilen Yol Haritası)
1. **Aşama 1 — Canlı Node Daemon Entegrasyonu (`kyrax-node`):** `main.rs` içinde `tokio` tabanlı P2P sunucu/istemci bağlantı yöneticisi (`KYRAX_P2P_BIND` + `KYRAX_BOOTSTRAP_PEERS`), `NetworkMessage`'a `ViewChange`/`NewView` eklenmesi, `HeightConsensusState` + `RoundTimeoutDriver` + `safe_sign_vote_persistent` döngüsünün ve `HeightConsensusState` kalıcı kaydının bağlanması, temel JSON-RPC durum uç noktasının (`KYRAX_RPC_BIND`) açılması.
2. **Aşama 2 — Çok Süreçli & Docker Devnet Doğrulaması:** 4 bağımsız `kyrax-node` ikilisinin (hem yerel süreçlerle hem `docker compose --profile devnet` ile) birbirine TCP/Noise XX üzerinden bağlanıp blok üretmesi, konteyner kapatma/açma ve ağ bölünmesi sonrası güvenli toparlanmasının test edilmesi.
3. **Aşama 3 — Dayanıklılık, Fuzzing & Üretim Hazırlığı:** 4 `cargo-fuzz` hedefinin sürekli CI koşumu, RocksDB/redb ve gerçek HSM/KMS sürücülerinin entegrasyonu, çok sunuculu WAN testleri ve bağımsız üçüncü taraf konsensüs/kriptografi denetimi (bu aşamalar tamamlanmadan `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE` durumu kaldırılamaz).
