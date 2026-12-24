# KYRAX Local Devnet Çalıştırma ve Test Kılavuzu

**Durum:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`  
Bu kılavuz yalnızca yerel geliştirme, çok düğümlü TCP/konsensüs doğrulaması ve fuzz/kalite kontrolleri içindir. Publish, Deploy, Mainnet veya halka açık testnet amaçlı değildir.

---

## 1. Tekrarlanabilir Rust Çoklu-Düğüm Testi (Docker Gerektirmez)

4 bağımsız düğüm (`val-1..4`), ayrı veri dizini, ayrı `0o600` `FileKeyManager` anahtarı, ayrı `SigningWatermark`, ayrı Noise XX `PeerId` ve gerçek `127.0.0.1` TCP soketleriyle doğrulama:

```bash
cargo test -p kyrax-node --test four_node_devnet -- --nocapture
```

Tüm çalışma alanı kontrolleri:

```bash
./scripts/verify-workspace.sh
```

---

## 2. Docker Compose ile 4 Bağımsız Node (Docker Engine + Compose v2 Gerektirir)

### Ön Koşullar
- Docker Engine 24+ ve Docker Compose v2 eklentisi

### Başlatma Komutları

```bash
chmod +x scripts/start-devnet.sh
./scripts/start-devnet.sh
# veya:
docker compose --profile devnet up --build -d
docker compose --profile devnet ps
```

### Beklenen Çıktılar ve Kontroller
- 4 validator konteyneri (`kyrax-val-1..4`) ve portal (`kyrax-developer-portal`) `Up` durumda olmalıdır.
- Her düğüm ayrı `/data` kalıcı hacminde (`val-1-data..val-4-data`) kendi `validator.key` (`0o600`) ve `node_state.stg` (`SigningWatermark`) dosyasını oluşturur.
- Prometheus metrikleri (`kyrax_is_live_network 0`, `kyrax_consensus_info{status="RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE"} 1`):
  - `curl -s http://127.0.0.1:9101/metrics` (`val-1`)
  - `curl -s http://127.0.0.1:9102/metrics` (`val-2`)
  - `curl -s http://127.0.0.1:9103/metrics` (`val-3`)
  - `curl -s http://127.0.0.1:9104/metrics` (`val-4`)

### Node Kapatma, Yeniden Başlatma ve Ağ Bölünmesi Komutları

```bash
# Bir node'u kapatıp yeniden başlatma (kalıcı watermark & anahtar korunur)
docker compose --profile devnet stop kyrax-validator-4
docker compose --profile devnet start kyrax-validator-4

# Ağ bölünmesi simülasyonu (val-3 ve val-4'ü izole etme ve yeniden birleştirme)
docker network disconnect kyrax-devnet kyrax-val-3
docker network disconnect kyrax-devnet kyrax-val-4
docker network connect kyrax-devnet kyrax-val-3
docker network connect kyrax-devnet kyrax-val-4
```

### Port Eşlemesi

| Servis | P2P TCP | RPC | Prometheus `/metrics` | Hacim |
|---|---|---|---|---|
| `kyrax-validator-1` | `26656` | `26657` | `9101` | `val-1-data` |
| `kyrax-validator-2` | `26666` | `26667` | `9102` | `val-2-data` |
| `kyrax-validator-3` | `26676` | `26677` | `9103` | `val-3-data` |
| `kyrax-validator-4` | `26686` | `26687` | `9104` | `val-4-data` |
| `kyrax-developer-portal` | — | `3000` | — | *(workspace)* |

---

## 3. `cargo-fuzz` Hedefleri (Nightly Rust + `cargo-fuzz` Gerektirir)

```bash
rustup toolchain install nightly
cargo install cargo-fuzz
cd fuzz
cargo +nightly fuzz run fuzz_signature -- -max_total_time=60
cargo +nightly fuzz run fuzz_vote_deserialize -- -max_total_time=60
cargo +nightly fuzz run fuzz_qc_verify -- -max_total_time=60
cargo +nightly fuzz run fuzz_frame_header -- -max_total_time=60
```
