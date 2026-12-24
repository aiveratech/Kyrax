# KYRAX — Docker 4-Validator Devnet Hazırlık ve Doğrulama Raporu

**Durum:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`  
**Genel Sonuç:** `DOĞRULANAMADI` (Docker yapılandırma dosyaları, çok aşamalı Dockerfile, sırrı sızdırmayan entrypoint ve CI duman testi işi tamamlanıp sözdizimi olarak kontrol edildi; ancak bu makinede `docker` ve `docker compose` kurulu olmadığı için **hiçbir konteyner ayağa kaldırılmadı ve çalıştırılmadı**.)  
**Kısıtlar:** Sahte Docker çıktısı üretilmedi; çalıştırılmamış konteyner testi başarılı gösterilmedi; Compose/Dockerfile/entrypoint içinde gerçek gizli anahtar/seed/token barındırılmadı.

---

## Yapılan işlem

1. **`docker/devnet-entrypoint.sh` Oluşturuldu:**
   - Konteyner açılışında her validator için `kyrax-node --init-keys-only` çalıştırarak yalnızca o konteynere ait `/data` hacminde `0o600` izinli `validator.key` ve `p2p_static.key` üretir.
   - Sadece gizli olmayan açık kimlik özetini (`NodeIdentitySummary`) `/shared/identities/<node>.json` yoluna yazar; 4 validator'ın açık adresleri hazır olunca `jq` ile `/shared/genesis.json` dosyasını oluşturup `kyrax-node` sürecini `exec` eder.
2. **`Dockerfile` Güncellendi:**
   - `node-runtime` aşamasına `curl` (Docker sağlık kontrolü) ve `jq` (gizli-olmayan genesis derlemesi) eklendi, `/shared` dizini `kyrax` kullanıcısına tahsis edildi ve `ENTRYPOINT ["/usr/local/bin/devnet-entrypoint.sh"]` tanımlandı.
3. **`docker-compose.yaml` ve `scripts/start-devnet.sh` Güncellendi:**
   - Hizmetler `validator-1`, `validator-2`, `validator-3`, `validator-4` (`kyrax-validator-1..4`, `--profile devnet`) ve `kyrax-portal` olacak şekilde standartlaştırıldı.
   - Her validator ayrı kalıcı hacim (`val-1-data`..`val-4-data`), ayrı host portları (`26656/26657/9101` .. `26686/26687/9104`) ve `curl` `/status` healthcheck ile yapılandırıldı.
4. **`.github/workflows/ci.yml` Güncellendi:**
   - `docker-devnet` işi eklendi; runner üzerinde `docker info`, `docker compose --profile devnet config -q`, 4 validator'ı derleyip başlatma, `/status` (`finalized_height >= 2`) ve `/metrics` (`kyrax_is_live_network 0`) doğrulaması tanımlandı.

---

## İncelenen dosyalar

- `Dockerfile`
- `docker/devnet-entrypoint.sh`
- `docker-compose.yaml`
- `scripts/start-devnet.sh`
- `.github/workflows/ci.yml`
- `devnet/genesis.example.json`
- `.env.example` ve `devnet/node-1..4/.env.example`

---

## Gerçekten çalıştırılan komutlar

```bash
command -v docker || echo DOCKER_NOT_INSTALLED
docker compose version 2>&1 || echo DOCKER_COMPOSE_NOT_AVAILABLE
bash -n docker/devnet-entrypoint.sh scripts/start-devnet.sh scripts/verify-workspace.sh && echo SCRIPTS_BASH_OK
node -e "JSON.parse(require('fs').readFileSync('devnet/genesis.example.json','utf8')); console.log('GENESIS_JSON_OK')"
```

---

## Test sonuçları

- `bash -n docker/devnet-entrypoint.sh scripts/start-devnet.sh scripts/verify-workspace.sh`: **GEÇTİ** (`SCRIPTS_BASH_OK`).
- `devnet/genesis.example.json` JSON ayrıştırma: **GEÇTİ** (`GENESIS_JSON_OK`).
- Docker ikili dosyası kontrolü: **`DOCKER_NOT_INSTALLED`** (`/usr/bin/sh: 1: docker: not found`, **`DOCKER_COMPOSE_NOT_AVAILABLE`**).
- **Docker Compose Çalıştırma Sonucu:** **ÇALIŞTIRILAMADI / DOĞRULANAMADI.**

### Docker Kurulu Ortamda Çalıştırma Komutları ve Beklenen Çıktı

```bash
docker compose --profile devnet config -q
docker compose --profile devnet up --build -d validator-1 validator-2 validator-3 validator-4
curl -fsS http://127.0.0.1:26657/status
curl -fsS http://127.0.0.1:9101/metrics
docker compose --profile devnet down -v
```

Beklenen durum: 4 konteyner (`kyrax-validator-1..4`) `healthy` durumuna geçer, tümü `connected_peers == 3` ve aynı blok yüksekliğinde özdeş `latest_finalized_hash` raporlar, `consensus_status == "RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE"` olarak kalır.

---

## Başarısız testler

- Çalıştırılan betik sözdizimi ve JSON kontrollerinde başarısızlık yoktur; Docker motoru ortamda bulunmadığından konteyner testleri hiç başlatılamamıştır.

---

## Eksik bağımlılıklar

- **Docker Engine / Docker CLI (`docker`)**
- **Docker Compose v2 (`docker compose`)**

---

## Güvenlik riskleri

- `/shared` ortak hacmi konteynerler arasında açık `NodeIdentitySummary` ve `genesis.json` paylaşımı içindir; herhangi bir gizli anahtarın yanlışlıkla `/shared` dizinine yazılmaması `entrypoint` disiplinine bağlıdır (kodda gizli anahtarlar sadece `/data` altında `0o600` ile üretilir).
- `KYRAX_VALIDATOR_MODE=persistent-devnet` yalnızca yerel geliştirme içindir; donanım HSM olmadan üretim ortamında kullanılmamalıdır.
- Konteyner imajı `debian:bookworm-slim` ve `rust:1.80-slim-bookworm` üzerinde ağ erişimli bir CI/yerel Docker ortamında gerçek build testinden geçirilmeden imaj derleme uyumluluğu kesinleşmiş sayılmaz.

---

## Sonraki geliştirme adımları

1. Docker Engine + Compose v2 kurulu bir Linux makinede veya GitHub Actions `ubuntu-latest` üzerinde `.github/workflows/ci.yml` -> `docker-devnet` işini fiilen çalıştırıp doğrulamak.
2. Konteynerler için `read_only: true`, `cap_drop: ["ALL"]` ve `tmpfs` sertleştirme profillerini test etmek.
3. Çok makineli Docker Swarm/Kubernetes testnet manifestlerini yalnızca Docker duman testi geçtikten sonra eklemek.
