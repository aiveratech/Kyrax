# KYRAX — Gerçek Çoklu Node P2P ve Performans Doğrulama Raporu

**Durum:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`  
**Genel Sonuç:** `KISMEN DOĞRULANDI` (Aynı makinede `127.0.0.1` üzerinde 4 bağımsız `kyrax-node` işletim sistemi süreci tam doğrulandı; Docker konteynerleri ve 4 ayrı fiziksel sunucu / WAN ağı ortam eksikliği nedeniyle doğrulanamadı.)  
**Kısıtlar:** Publish/Deploy/Mainnet yapılmadı, GitHub'a push yapılmadı, kriptografik algoritmalar (`sha2`, `ed25519-dalek`, `Noise_XX_25519_ChaChaPoly_SHA256`) değiştirilmedi, repo içinde hiçbir gizli anahtar/seed/token üretilmedi.

---

## Yapılan işlem

1. **Dört Bağımsız OS Süreci + 12 Ayrı Port (`P2P`, `RPC`, `Metrics`):**
   - `crates/kyrax-node/tests/four_process_p2p.rs` içinde her node için bağımsız `KYRAX_NODE_ID`, `KYRAX_DATA_DIR`, `0o600` izinli `validator.key` ve `p2p_static.key`, ayrı `SigningWatermark` + `node_state.stg` ve ayrı 3 port (`KYRAX_P2P_BIND`, `KYRAX_RPC_BIND`, `KYRAX_METRICS_BIND` + `KYRAX_SERVE_METRICS=1`) doğrulandı.
   - Zincir bootstrap topolojisi (`node-2 -> node-1`, `node-3 -> node-2`, `node-4 -> node-3`) ile düğümlerin yalnızca başlangıç komşusundan tam mesh'e (`connected_peers == 3`) `PeerAnnounce` / `PeerList` keşfiyle ulaştığı kanıtlandı.
   - Tüm 4 düğümün dedicated Prometheus `/metrics` uç noktaları (`kyrax_is_live_network 0`, `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`, `kyrax_connected_peers 3`, `kyrax_finalized_height`) HTTP üzerinden sorgulanarak doğrulandı.
2. **Gerçek Çok Turlu Liveness ve Yeniden Bağlanma Sertleştirmesi (`crates/kyrax-node/src/daemon.rs`):**
   - Çok düğümlü `consensus_scenarios` testi çalıştırılırken tespit edilen iki gerçek liveness kusuru düzeltildi:
     - `progress_consensus` içindeki ölü `else if` dalı ayrıştırılarak önbelleğe alınmış `BlockProposal` üzerinden `Prepare` oylaması düzeltildi.
     - `RoundTimeoutDriver` zaman aşımında `ViewChange(next_round)` yayınlandığında `timeout_driver.enter_round(next_round, now)` çağrılarak çevrimdışı kalan bir sonraki tur önericisinde tıkanma (deadlock) engellendi; `PeerConnected` olayında mevcut yüksekliğin etkin `SignedNewView` ve bekleyen `ViewChange` mesajlarının da yeni bağlanan eşe iletilmesi sağlandı.
3. **10 Otomatik P2P/Konsensüs Senaryosu + Gerçek Ölçümler:**
   - Debug ve `--release` profillerinde önyükleme-finalizasyon süresi, Noise XX TCP `Ping/Pong` RTT gecikmesi, node kapatma/yeniden bağlanma+senkronizasyon süresi, canlı süreç `VmRSS` bellek kullanımı ve Ed25519 işlem/oy doğrulama gecikmesi doğrudan ölçüldü.

---

## İncelenen dosyalar

- `crates/kyrax-node/src/daemon.rs` — Gerçek async Noise XX P2P döngüsü, keşif, timeout/view-change, `Commit` QC sync, `/status`, `/block/:height`, `/metrics`.
- `crates/kyrax-node/src/metrics.rs` — Prometheus metrik dışa aktarımı (`RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE` etiketi).
- `crates/kyrax-node/tests/four_process_p2p.rs` — 4 bağımsız OS süreci tam P2P + 12 port + `/metrics` + saldırı reddi + `val-4` kapatma/yeniden başlatma testi.
- `crates/kyrax-node/tests/consensus_scenarios.rs` — 2/4 çevrimdışı güvenli durma & 3/4 toparlanma, canlı Byzantine equivocation ve eski `BlockProposal` reddi + Ed25519 doğrulama mikro-ölçümü.
- `crates/kyrax-node/tests/four_node_devnet.rs` — Tek süreç içi deterministik 4-node simülasyon/ağ bölünmesi testi (gerçek süreç testinden ayrı tutulmuştur).
- `crates/kyrax-network/src/lib.rs` ve `crates/kyrax-network/src/transport.rs` — `Noise_XX_25519_ChaChaPoly_SHA256`, `PeerRateLimiter`, `ReplayCache`, `FutureMessageBuffer`.

---

## Gerçekten çalıştırılan komutlar

```bash
command -v docker || echo DOCKER_NOT_INSTALLED; docker compose version 2>&1 || echo DOCKER_COMPOSE_NOT_AVAILABLE
export PATH="$HOME/.cargo/bin:$PATH"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features -q
cargo test -p kyrax-node --test four_process_p2p -- --nocapture
cargo test --release -p kyrax-node --test four_process_p2p -- --nocapture
cargo test --release -p kyrax-node --test consensus_scenarios -- --nocapture
cargo build --workspace --release
npm run lint && npm run build
```

---

## Test sonuçları

### 1. Tek Makine (4 Bağımsız OS Süreci) vs 4 Ayrı Fiziksel Makine (WAN) Ayrımı

| Kapsam | Durum | Açıklama |
|---|---|---|
| Tek makinede `127.0.0.1` üzerinde 4 bağımsız `kyrax-node` OS süreci | **DOĞRULANDI** | 4 ayrı PID, 4 ayrı geçici veri/anahtar/watermark dizini, 12 ayrı loopback TCP portu üzerinden gerçek Noise XX TCP handshake, keşif, konsensüs ve kurtarma çalıştırıldı. |
| 4 ayrı fiziksel/bulut sunucu (WAN, NAT, gerçek ağ gecikmesi, saat kayması) | **DOĞRULANAMADI** | Bu ortam tek yerel Linux container/host olduğundan çoklu makine WAN testi ve NAT geçişi gerçekleştirilmedi. |
| Docker Compose ile 4 izole konteyner | **DOĞRULANAMADI** | Ortamda `docker` ve `docker compose` kurulu değil (`docker: not found`). |

### 2. Gerçek Süreç Testi Çıktıları ve Ölçülen Performans (`--release` vs `debug`)

> **Simülasyon / Gerçek Ölçüm Ayrımı:** `kyrax-consensus::sim` ve `four_node_devnet` bellekte çalışan durum makinesi simülasyonlarıdır (ağ gecikmesi içermez). Aşağıdaki performans tablosu yalnızca gerçek çoklu OS süreci (`four_process_p2p`, `consensus_scenarios`) çalıştırmalarından elde edilen **ölçülmüş** değerlerdir:

| Metrik (Ölçüm Türü: Gerçek OS Süreçleri / Donanım) | Debug (`dev`) Profili | Release (`--release`) Profili |
|---|---|---|
| 4 node başlangıç -> tam mesh (`peers=3`) & `height >= 2` finalizasyon (`boot_to_h2`) | `4525 ms` | `694 ms` |
| Noise XX TCP `Ping(7777)` -> `Pong(7777)` localhost RTT (`ping_pong_us`) | `329,550 µs` (`~329.6 ms`) | `81,833 µs` (`~81.8 ms`) |
| `val-4` kapatma -> yeniden başlatma -> P2P bağlanma + `height=3` sync | `448 ms` | `308 ms` |
| Canlı süreç RAM tüketimi (`/proc/<pid>/status` `VmRSS`, 4 süreç) | `10,528 – 13,928 KiB` | `6,248 – 8,200 KiB` |
| Ed25519 `SignedTransaction` doğrulama (`x500` gerçek CPU) | `13,804.65 µs/tx` | `53.35 µs/tx` (`~18.7k tx/s`) |
| Ed25519 `SignedConsensusVote` doğrulama (`x500` gerçek CPU) | `12,162.56 µs/vote` | `55.15 µs/vote` (`~18.1k vote/s`) |

- **Release P2P Çıktısı (`four_process_p2p`):**
  - `node-1..4` arası `h4_hash=0xf520d160bb553a8efdbad84038d403704a2f7a14b665453298d740bde407e6bf` tüm 4 süreçte özdeş, `qc_voters=3`, `wm_h=6`, `vote_sig_ok=true`.
  - `val-1` saldırı reddi: `invalid 3 -> 6`, `stale 0 -> 5`.
- **Workspace Test Toplamı:** `63 / 63 passed; 0 failed; 0 ignored`.

---

## Başarısız testler

- Son çalışan doğrulama turunda **başarısız test yoktur** (`0 failed`).
- *(Geliştirme sürecindeki şeffaf kayıt)* İlk koşuda `two_validator_disconnect_halts_safely_and_byzantine_equivocation_rejected_over_p2p` testi, `Ping/Pong` senkronizasyon bariyeri eksikliği, `KYRAX_MAX_HEIGHT=6` sınırı ve `RoundTimeoutDriver` zaman aşımı sonrası tur artırmama hatası nedeniyle başarısız olmuş; bu üç gerçek neden düzeltildikten sonra hem `dev` hem `--release` profillerinde art arda geçmiştir.

---

## Eksik bağımlılıklar

1. **Docker & Docker Compose:** `docker: not found` — Konteyner içi P2P ağı çalıştırılamadı.
2. **cargo-fuzz & Nightly:** `cargo-fuzz` kurulu değil (`no such command: fuzz`).
3. **Çoklu Fiziksel/Sanal Makine Ortamı:** Ayrı hostlar arası WAN, TLS/DNS/NAT, yüksek gecikmeli ağ ve NTP saat kayması testi ortamda mevcut değil.

---

## Güvenlik riskleri

- **Loopback (`127.0.0.1`) Sınırı:** Tüm süreç testleri sıfır paket kayıplı loopback üzerinde çalışmıştır; gerçek WAN koşullarında TCP bağlantı kesintileri ve Sybil/Eclipse saldırı yüzeyleri henüz test edilmemiştir.
- **Mempool & İşlem Gossip Bağlantısı Yok:** Mevcut node daemon konsensüsü deterministik aday blok hash'leri üzerinden yürütür; canlı P2P işlem havuzu ve `kyrax-execution` durum kökü entegrasyonu tamamlanmamıştır.
- **Depolama Motoru:** `AtomicFileStorage` devnet güvenliği sağlar ancak büyük ölçekli durum için WAL/compaction destekli RocksDB veya `redb` gereklidir.
- **`RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`:** Sistem üretim veya Mainnet için hazır değildir.

---

## Sonraki geliştirme adımları

1. CI (`ubuntu-latest`) veya Docker kurulu bir makinede `docker-devnet` işini gerçek konteynerlerle çalıştırmak.
2. Kademlia/statik peer skorlama ve anti-Eclipse korumasını `kyrax-network` içine eklemek.
3. İşlem mempool P2P gossip ve `kyrax-execution` durum kökü uygulamasını blok teklif döngüsüne bağlamak.
4. En az 4 ayrı sunucuda WAN gecikme/paket kaybı simülasyonlu (`tc netem`) multi-host testnet provası yapmak.
