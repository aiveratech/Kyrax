# kyrax-validator

Doğrulayıcı yaşam döngüsü ve güvenli imzalama sınırı.

- **Sorumluluk:** `ValidatorStatus`, `SigningWatermark` yüksek filigran koruması, `ValidatorNode`.
- **İç Bağımlılıklar:** `kyrax-types`, `kyrax-cryptography`, `kyrax-consensus`.
- **Hata Yönetimi:** `ValidatorError` (`RollbackAttempt`, `DoubleSignPrevented`).
- **Testler:** `high_watermark_prevents_double_signing`.
