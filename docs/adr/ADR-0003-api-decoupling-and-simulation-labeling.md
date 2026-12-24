# ADR-0003: API Katmanının Ayrıştırılması ve Simülasyon Etiketlemesi

- **Tarih:** 2026-12-24
- **Durum:** Kabul Edildi

## Karar

Web Developer Portal ve Block Explorer doğrudan çekirdek düğüm belleğine bağlanmaz; `/api/v1/*` sürümlemeli HTTP sözleşmesi üzerinden haberleşir.

Gerçek bir KYRAX Devnet/Testnet düğümü bağlı olmadığı sürece:
- Tüm API yanıtları açıkça `"dataSource": "SIMULATED"` ve `"isLiveBlockchain": false` alanlarını taşır.
- Kullanıcı arayüzünde `SIMÜLASYON` ibaresi görünür tutulur; hiçbir simüle veri gerçek ağ istatistiği olarak sunulmaz.
