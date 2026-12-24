# KYRAX — Faz C/D Uygulama ve Testnet Hazırlık Raporu

**Depo:** `https://github.com/aiveratech/Kyrax`  
**Durum:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`  
**Tarih:** 2026-12-24  
**Kriptografik Algoritmalar:** Değiştirilmedi (`sha2`, `ed25519-dalek`, `OsRng`, Noise XX için pure-Rust `snow` — Curve25519/ChaCha20-Poly1305/SHA-256). Özel kriptografi üretilmedi.

> **Önemli Dürüstlük Beyanı:** Bu rapor yalnızca bu ortamda gerçekten derlenen, çalıştırılan ve doğrulanan çıktıları içerir. `docker`, `docker-compose`, `cargo-fuzz` ve `.git` (GitHub push erişimi) bu ortamda kurulu/bağlı değildir; canlı çok sunuculu WAN testi, Docker konteyner koşumu, `cargo-fuzz` koşumu, GitHub `main` push, commit SHA ve yeni GitHub Actions sonucu **bu ortamda gerçekleştirilmemiştir**. Web portalı (`server.ts`) kesin olarak `dataSource: "SIMULATED"`, `isLiveBlockchain: false`, `rustNodeConnected: false` etiketini korumaktadır.

---

## 1. Tamamlanan / Kısmen Tamamlanan / Açık İşler

### Tamamlanan Bileşenler (Bu ortamda derlendi ve test edildi)
- **AUD-001, AUD-002, AUD-004, AUD-005, AUD-007, AUD-008, AUD-009, AUD-010, AUD-012** (önceki fazlarda kapatıldı, tüm testler regresyonsuz geçiyor).
- **AUD-003 (Devnet Anahtar Yönetimi & HSM Arayüzü):** `KeyManager`, `EphemeralKeyManager`, `FileKeyManager` (`KYXKEY01` magic + SHA-256 checksum + Unix `0o600` + atomik yazma/`sync_all()`/rename + atomik yedekleme + `REDACTED` Debug), `HsmConfig`/`HsmProvider`/`ExternalHsmKeyManager`, `bootstrap_node_with_hsm` fail-closed üretim reddi (`MissingHsmProvider` ve `ConsensusNotProductionReady`).
- **AUD-006 (Çok Turlu Protokol Mesajları & Timeout Sürücüsü):** `ViewChangeMessage`/`SignedViewChange`, `NewViewMessage`/`SignedNewView`, `RoundTimeoutDriver` (sınırlı üstel backoff) ve `HeightConsensusState::apply_new_view`.
- **AUD-011 (Şifreli TCP + Noise XX P2P Taşıyıcısı — Loopback Doğrulamalı):** `NoiseTcpListener`, `dial_noise_tcp`, `NoiseTcpConnection`, `decode_frame_header`, `derive_peer_id`, `ReplayCache`, `PeerRateLimiter`, `FutureMessageBuffer` ekleme öncesi doğrulama.
- **Node Gözlemlenebilirlik Metrikleri:** `NodeMetrics` ve Prometheus 0.0.4 çıktı formatı (`kyrax_is_live_network 0`, `kyrax_consensus_info{status="RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE"} 1`), `KYRAX_METRICS_BIND` / `KYRAX_SERVE_METRICS=1` ile salt-okunur `/metrics`.
- **Web Portal Ayrımı:** `server.ts` kontrol edildi; tüm uç noktalar `dataSource: "SIMULATED"` ve `isLiveBlockchain: false` döndürmekte, `/api/v1/health` içinde `rustNodeConnected: false` kalmaktadır.

### Kısmen Tamamlananlar (Kod mevcut, ek entegrasyon/dış ortam gerekli)
- **AUD-003:** Gerçek donanım HSM/KMS sürücüsü (PKCS#11 / AWS KMS / Vault) ve yüksek hacimli RocksDB/redb depolama motoru henüz entegre edilmedi.
- **AUD-006:** `SignedViewChange`/`SignedNewView` ve `RoundTimeoutDriver` birim testlerinden geçti; ancak düğümler arası canlı P2P olay döngüsünde tam otomatik round ilerletme orkestrasyonu ve resmi TLA+/Isabelle ispatı henüz yapılmadı.
- **AUD-011:** Şifreli Noise XX TCP transport loopback (`127.0.0.1:0`) üzerinde doğrulandı; Kademlia peer keşfi, NAT geçişi, çok bağlantılı yönetici (peer pool) ve çok sunuculu WAN testi henüz yapılmadı.
- **Docker 4-Düğümlü Testnet:** `docker-compose.yaml` (yorum düzeltildi, `val-1-data..val-4-data` kalıcı hacimler, `KYRAX_KEY_FILE=/data/validator.key`, `KYRAX_VALIDATOR_MODE=persistent-devnet`, `KYRAX_METRICS_BIND=0.0.0.0:9100`) ve `Dockerfile` (`Cargo.lock`, `/data` 0700 non-root `kyrax`) hazırlandı; **ancak Docker daemon bu ortamda kurulu olmadığı için çalıştırılmadı**.
- **Fuzzing:** `fuzz/Cargo.toml` ve 4 hedef (`fuzz_signature`, `fuzz_vote_deserialize`, `fuzz_qc_verify`, `fuzz_frame_header`) nightly CI için eklendi; **ancak `cargo-fuzz` kurulu olmadığı için çalıştırılmadı**. Yerine `decode_frame_header` için deterministik tohumlu 5.000 adımlı stres testi `cargo test` içinde doğrulandı.

### Açık İşler
1. 4 düğümlü Docker Compose çalıştırma, konteyner restart ve ağ bölünmesi (`docker network disconnect`) testlerinin Docker kurulu ortamda çalıştırılması.
2. Nightly Rust + `cargo-fuzz` ile `fuzz/` altındaki 4 hedefin uzun süreli çalıştırılması.
3. Kademlia peer discovery, blok/QC sync olay döngüsü ve `ViewChange`/`NewView` ağ yayılımı entegrasyonu.
4. Gerçek HSM/KMS sürücü adaptörü ve RocksDB/redb depolama motoru.
5. Bağımsız üçüncü taraf konsensüs ve kriptografi güvenlik denetimi (Mainnet öncesi zorunlu).

---

## 2. TCP + Noise XX vs QUIC Teknik Karşılaştırması

| Kriter | TCP + Noise XX (`tokio` + `snow 0.9`) — **SEÇİLDİ** | QUIC (`quinn` + TLS 1.3) |
|---|---|---|
| Docker / Kurumsal Ağ / Firewall uyumu | Yüksek (standart TCP portları) | Orta (UDP bazı ağlarda engellenebilir) |
| Bağımlılık ve derleme yüzeyi | Pure-Rust `snow`, OpenSSL/C bağımlılığı yok | Daha geniş crate grafiği (`quinn`, `rustls`, UDP) |
| Karşılıklı kimlik doğrulama | `Noise_XX_25519_ChaChaPoly_SHA256`, ileri gizlilik (forward secrecy), statik anahtardan türetilmiş `PeerId` | X.509 sertifika yönetimi gerektirir |
| Çoklu akış / HoL blocking | Tek sıralı akış (küçük konsensüs zarfları için yeterli) | Doğal multi-stream ve 0-RTT geçişi |

**Gerekçe:** Faz C/D yerel devnet ve testnet hazırlığı için en düşük bağımlılık yüzeyiyle denetlenmiş, deterministik, karşılıklı kimlik doğrulamalı şifreli kanal TCP + Noise XX ile elde edildi. Blok senkronizasyonunda baş-sıra tıkanması (head-of-line blocking) ölçülürse `PeerNetwork` arayüzü arkasında QUIC tekrar değerlendirilebilir.

---

## 3. Matematiksel Kilit Değiştirme Değişmezi (AUD-006)

`f < n/3` Bizans oy gücü varsayımı altında bir `(height, round)` için kilit `(locked_hash, locked_round)` yalnızca aşağıdaki koşullar **aynı anda** sağlandığında değiştirilebilir:
1. Sunulan `QuorumCertificate` (`qc`) kriptografik olarak doğrulanmıştır (`chain_id`, tüm oylarda Ed25519 imzası, adres eşleşmesi, aktif validator üyeliği, tekil oylar, `checked_add` ile `power >= floor(2 * total / 3) + 1`).
2. `qc.height == state.height` ve `qc.phase == VotePhase::Prepare`.
3. `qc.round < new_round`.
4. Mevcut bir kilit varsa `qc.round > locked_round` (veya `qc.round == locked_round && qc.block_hash == locked_hash`).
5. `SignedNewView` içinde deterministic round-robin lider imzası doğrulanmıştır ve `selected_qc`, `> 2/3` tekil `SignedViewChange` mesajındaki **en yüksek turlu doğrulanmış `Prepare` QC** ile birebir eşleşir (çelişkili aynı-tur QC varsa `SafetyInvariantViolation`).

---

## 4. Bulgu — Dosya — Fonksiyon — Test — Doğrulama Eşleştirmesi

| Alan | Dosya | Başlıca Fonksiyon / Yapı | Doğrulayan Test | Sonuç |
|---|---|---|---|---|
| AUD-003 | `crates/kyrax-validator/src/key_manager.rs` | `KeyManager`, `FileKeyManager::{load_or_create,load,backup_to}`, `ExternalHsmKeyManager::connect` | `file_key_manager_enforces_permissions_backup_and_corruption_checks`, `external_hsm_manager_rejects_empty_configuration` | Geçti |
| AUD-003 | `crates/kyrax-validator/src/lib.rs` | `ValidatorNode::{from_key_manager_and_store,safe_sign_vote_persistent}` | `persistent_file_key_and_watermark_survive_restart_and_block_double_sign`, `write_before_sign_aborts_without_advancing_watermark_on_io_failure` | Geçti |
| AUD-003 | `crates/kyrax-node/src/lib.rs`, `src/main.rs` | `bootstrap_node_with_hsm`, `ValidatorRunMode`, `KYRAX_KEY_FILE` | `refuses_production_validator_mode_without_hsm_and_while_consensus_unproven`, `persistent_devnet_file_key_manager_restart_backup_and_corruption_checks`, `disk_write_failure_aborts_before_signing_or_advancing_watermark` | Geçti |
| AUD-006 | `crates/kyrax-consensus/src/view_change.rs` | `SignedViewChange`, `SignedNewView::{build_and_sign,verify}`, `RoundTimeoutDriver`, `HeightConsensusState::apply_new_view` | `new_view_selects_highest_qc_and_rejects_hidden_lock_or_wrong_proposer`, `timeout_driver_applies_bounded_exponential_backoff` | Geçti |
| AUD-011 | `crates/kyrax-network/src/transport.rs`, `src/lib.rs` | `NoiseTcpListener`, `dial_noise_tcp`, `decode_frame_header`, `derive_peer_id`, `ReplayCache`, `FutureMessageBuffer::push` | `frame_header_rejects_zero_and_oversized_before_alloc`, `noise_tcp_mutual_auth_vote_exchange_replay_and_buffer_guard`, `noise_tcp_rejects_chain_id_mismatch_and_supports_reconnect` | Geçti |
| Metrikler | `crates/kyrax-node/src/metrics.rs` | `NodeMetrics::render_prometheus` | `renders_prometheus_metrics_with_prototype_status` | Geçti |
| Fuzz Hazırlık | `fuzz/Cargo.toml`, `fuzz/fuzz_targets/*.rs` | 4 libFuzzer hedefi | *`cargo-fuzz` ortamda yok — çalıştırılmadı* | Çalıştırılmadı |
| Testnet Compose | `docker-compose.yaml`, `Dockerfile` | 4 düğüm + kalıcı hacimler + portlar | *`docker` ortamda yok — çalıştırılmadı* | Çalıştırılmadı |

---

## 5. Bu Ortamda Gerçekten Çalıştırılan Doğrulama Komutları

- `cargo fmt --all && cargo fmt --all -- --check` → **Başarılı** (`exit 0`, `FMT_OK`)
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` → **Başarılı** (`exit 0`, `CLIPPY_OK`; yalnızca Cargo 1.101 manifest kullanılmayan bağımlılık bilgilendirme uyarıları mevcut)
- `cargo test --workspace --all-features` → **Başarılı** (**57 passed; 0 failed; 0 ignored**)
  - `kyrax-consensus`: 19 passed
  - `kyrax-core`: 2 passed
  - `kyrax-cryptography`: 4 passed
  - `kyrax-execution`: 4 passed
  - `kyrax-ledger`: 3 passed
  - `kyrax-network`: 6 passed
  - `kyrax-node` (lib): 3 passed
  - `kyrax-node` (`end_to_end`): 1 passed
  - `kyrax-node` (`restart_safety`): 3 passed
  - `kyrax-storage`: 3 passed
  - `kyrax-types`: 3 passed
  - `kyrax-validator`: 6 passed
- `cargo build --workspace --release` → **Başarılı** (`exit 0`, `RELEASE_OK`)
- Release binary smoke testleri (`./target/release/kyrax-node`):
  - `KYRAX_VALIDATOR_MODE=dev-ephemeral` → `exit 0`, `key_backend=EphemeralMemory`, `is_live_network=false`
  - `KYRAX_VALIDATOR_MODE=persistent-devnet` (1. açılış) → `exit 0`, `validator.key` izinleri `600`, `key_backend=DevnetFile`, adres: `kyx1_a3a2c1deb5b9adb95cab315d7a917eaff54edd063897ccd25fb3044e0a70192e`
  - `KYRAX_VALIDATOR_MODE=persistent-devnet` (2. açılış) → `exit 0`, aynı adres geri yüklendi
  - `KYRAX_VALIDATOR_MODE=production` → `exit 1` (fail-closed: `production validator mode requires an external HSM/KMS key provider`)

### Çalıştırılamayanlar (Dürüstlük Kaydı)
- `docker compose --profile devnet up` (ortamda `docker` / `docker-compose` yok)
- `cargo fuzz run ...` (ortamda `cargo-fuzz` yok)
- Çok sunuculu WAN P2P testi ve gerçek ağ bölünmesi testi
- `git push origin main`, commit SHA ve yeni GitHub Actions sonucu (ortamda `.git` deposu yok; değişiklikler AI Studio GitHub aktarımı üzerinden gönderilmelidir)
