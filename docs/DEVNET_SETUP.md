# KYRAX — Yerel Devnet Kurulum ve Doğrulama Kılavuzu

**Durum:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`  
**Kapsam:** 4 bağımsız `kyrax-node` yerel OS sürecini veya 4 izole Docker Compose validator konteynerini sıfırdan çalıştırma adımları. (Hiçbir gizli anahtar, seed veya kişisel erişim token'ı içermez ve istemez.)

---

## Yapılan işlem

- Dört düğümlü yerel devnet ortamı için hem **doğrudan Cargo/OS süreç çalıştırma** hem de **Docker Compose (`validator-1..4`)** kurulum belgeleri birleştirildi.
- Tüm ortam değişkenleri (`KYRAX_NODE_ID`, `KYRAX_NETWORK`, `KYRAX_CHAIN_ID`, `KYRAX_VALIDATOR_MODE`, `KYRAX_DATA_DIR`, `KYRAX_KEY_FILE`, `KYRAX_P2P_BIND`, `KYRAX_RPC_BIND`, `KYRAX_METRICS_BIND`, `KYRAX_SERVE_METRICS`, `KYRAX_BOOTSTRAP_PEERS`, `KYRAX_GENESIS_FILE`, `KYRAX_LOG_LEVEL`) kaynak kodla birebir eşleştirildi.

---

## İncelenen dosyalar

- `crates/kyrax-node/src/lib.rs`
- `crates/kyrax-node/src/main.rs`
- `crates/kyrax-node/src/daemon.rs`
- `.env.example` ve `devnet/node-1..4/.env.example`
- `docker-compose.yaml`, `Dockerfile`, `docker/devnet-entrypoint.sh`, `scripts/start-devnet.sh`

---

## Gerçekten çalıştırılan komutlar

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo test -p kyrax-node --test four_process_p2p -- --nocapture
cargo test -p kyrax-node --test consensus_scenarios -- --nocapture
bash -n docker/devnet-entrypoint.sh scripts/start-devnet.sh scripts/verify-workspace.sh
node -e "JSON.parse(require('fs').readFileSync('devnet/genesis.example.json','utf8'))"
command -v docker || echo DOCKER_NOT_INSTALLED
```

---

## Test sonuçları

### Yöntem A — Doğrudan 4 Bağımsız OS Süreciyle Çalıştırma (**DOĞRULANDI**)

Yerel Linux ortamında Docker gerekmeden 4 gerçek `kyrax-node` sürecini otomatik başlatıp P2P + konsensüs + saldırı reddi + yeniden başlatma testlerini koşmak için:

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo test --release -p kyrax-node --test four_process_p2p -- --nocapture
cargo test --release -p kyrax-node --test consensus_scenarios -- --nocapture
```

Her düğüm otomatik olarak ayrı geçici veri dizini, `0o600` izinli `validator.key` + `p2p_static.key`, ayrı `SigningWatermark` ve 3 ayrı TCP portu (P2P, RPC, Prometheus Metrics) kullanır.

### Yöntem B — Docker Compose ile 4 Validator Konteyneri (**BU ORTAMDA DOĞRULANAMADI**)

Docker Engine ve Compose v2 kurulu bir makinede:

```bash
docker compose --profile devnet config -q
./scripts/start-devnet.sh
# veya yalnızca validator'lar:
docker compose --profile devnet up --build -d validator-1 validator-2 validator-3 validator-4
```

Düğüm port eşleşmesi:
- `validator-1`: P2P `26656`, RPC `26657`, Metrics `9101`
- `validator-2`: P2P `26666`, RPC `26667`, Metrics `9102`
- `validator-3`: P2P `26676`, RPC `26677`, Metrics `9103`
- `validator-4`: P2P `26686`, RPC `26687`, Metrics `9104`
- `kyrax-portal`: Web UI `3000` (yalnızca yerel simülasyon gösterge paneli)

Durum ve metrik kontrolü:

```bash
curl -fsS http://127.0.0.1:26657/status
curl -fsS http://127.0.0.1:9101/metrics
docker compose --profile devnet down -v
```

---

## Başarısız testler

- Doğrudan Cargo süreç testleri ve betik sözdizimi kontrollerinde başarısızlık yoktur (`0 failed`).

---

## Eksik bağımlılıklar

- Bu geliştirme ortamında `docker` ve `docker compose` kurulu değildir; bu nedenle Yöntem B yalnızca sözdizimi olarak doğrulanmış olup Docker kurulu başka bir makinede veya CI runner'ında çalıştırılmalıdır.

---

## Güvenlik riskleri

- `KYRAX_VALIDATOR_MODE=persistent-devnet` anahtarları `KYRAX_DATA_DIR` içinde yerel dosya (`FileKeyManager`) olarak saklar; **yalnızca yerel devnet içindir**.
- `KYRAX_VALIDATOR_MODE=production` donanım HSM/KMS yapılandırılmadan bilerek fail-closed hata verir.
- Üzerinde gerçek ekonomik değer bulunan ağlarda çalıştırmayın (`RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`).

---

## Sonraki geliştirme adımları

1. Docker kurulu ortamda `./scripts/start-devnet.sh` betiğini çalıştırıp `validator-1..4` sağlık durumunu doğrulamak.
2. Konteyner log ve Prometheus metriklerinin Grafana şablonlarına bağlanması.
