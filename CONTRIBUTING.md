# Katkı Rehberi (CONTRIBUTING.md)

## Temel Kurallar

1. **Gizli Anahtar Güvenliği:** Private key, seed phrase veya erişim anahtarlarını hiçbir zaman kaynak koda, test fixture'larına, loglara veya frontend yapılandırmasına yazmayın.
2. **ADR Zorunluluğu:** Protokol, kriptografi, veri yapısı veya ağ katmanını etkileyen her önemli mimari karar `docs/adr/` altında kayıt altına alınmalıdır.
3. **Kriptografi Politikası:** Yeni veya özel kriptografik ilkel (primitive) eklemek yasaktır. Yalnızca denetlenmiş kütüphaneler kullanılır.
4. **Dürüstlük İlkesi:** Test edilmemiş kodu çalışıyor gibi işaretlemeyin; simüle edilmiş veriyi gerçek ağ verisi gibi sunmayın.
5. **Doğrulama:** Pull Request açmadan önce `cargo fmt`, `cargo clippy`, `cargo test` ve web portalı için `npm run lint && npm run build` çalıştırılmalıdır.
