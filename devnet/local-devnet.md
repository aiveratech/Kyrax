# KYRAX Local Devnet Çalıştırma Kılavuzu (Phase 5 Şablonu)

Bu kılavuz Docker yüklü bir Linux/macOS makinede **4 doğrulayıcılı** (`n = 4 >= 3(1) + 1`) yerel geliştirme ağı şablonunu başlatmak içindir.

## Ön Koşullar

- Docker Engine & Docker Compose v2
- Rust 1.80+ (isteğe bağlı, yerel `cargo test` için)

## Başlatma

```bash
chmod +x scripts/start-devnet.sh
./scripts/start-devnet.sh
```

veya doğrudan:

```bash
docker compose --profile devnet up --build -d
```

## Düğüm Port Eşlemesi

| Düğüm | P2P Port | RPC Port |
| :--- | :--- | :--- |
| `kyrax-val-1` (bootstrap) | `26656` | `26657` |
| `kyrax-val-2` | `26666` | `26667` |
| `kyrax-val-3` | `26676` | `26677` |
| `kyrax-val-4` | `26686` | `26687` |
| `kyrax-developer-portal` | — | `3000` |

## Güvenlik Uyarısı

Bu yapılandırma yalnızca yerel araştırma ve geliştirme içindir; `genesis.example.json` dosyası gerçek anahtar veya ekonomik değer içermez.
