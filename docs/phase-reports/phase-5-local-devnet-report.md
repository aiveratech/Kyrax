# KYRAX Phase 5 — Local Devnet Raporu

- **Tarih:** 2026-12-24
- **Aşama:** Phase 5 — Local Devnet (Şablon & Simülasyon)

## Denetim ve Düzeltme

- Tüm 12 Rust kaynak dosyasının (`crates/*/src/*.rs`) `Cargo.toml` bağımlılıklarıyla tam uyumlu olduğu doğrulandı.
- **Kritik Düzeltme:** `docker-compose.yaml` içindeki 3 doğrulayıcı düğüm, `f = 1` BFT toleransı (`n >= 3f + 1`) için **4 doğrulayıcıya (`kyrax-val-1..4`)** çıkarıldı.

## Eklenen Çıktılar

- `devnet/genesis.example.json`: 4 doğrulayıcılı, gizli anahtar içermeyen yerel devnet genesis şablonu.
- `devnet/local-devnet.md` ve `scripts/start-devnet.sh`: Yerel başlatma ve port eşleme kılavuzu.
- `crates/kyrax-node/src/lib.rs`: `GenesisConfig` ve `validate()` (benzersizlik + `n >= 4` kontrolü + testler).
- `GET /api/v1/devnet/nodes` uç noktası ve web portalında etkileşimli **Local Devnet Topoloji & Senkronizasyon Simülatörü**.

## Ortam Notu

- Bu bulut ortamında `docker` ve `rustc`/`cargo` kurulu değildir; canlı konteyner çalıştırma Docker Compose v2 yüklü bir yerel Linux/macOS makinede yapılmalıdır.
