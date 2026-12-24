# ADR-0007: Yerel Devnet Topolojisi (`n = 4`) ve Genesis Doğrulama

- **Tarih:** 2026-12-24
- **Durum:** Kabul Edildi (Phase 5 Şablonu)

## Denetim Bulgusu

İlk `docker-compose.yaml` şablonu 3 doğrulayıcı düğüm tanımlıyordu; ancak kısmi senkron BFT hata toleransında (`n >= 3f + 1`) tek bir arızalı/Byzantine düğüme (`f = 1`) tolerans göstermek için en az **4 doğrulayıcı** gerekir.

## Karar

- `docker-compose.yaml` 4 doğrulayıcı düğüme (`kyrax-val-1..4`) güncellendi.
- `kyrax-node::GenesisConfig::validate()` yerel devnet başlangıcında `n >= 4`, benzersiz ID/adres ve sıfırdan büyük oy gücünü zorunlu kılar.
- `devnet/genesis.example.json` hiçbir özel anahtar veya gerçek ekonomik varlık içermez.
