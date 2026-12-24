# kyrax-cryptography

Denetlenmiş kriptografik standartlar sarmalayıcısı. KYRAX özel kriptografik algoritma icat etmez.

- **Sorumluluk:** Domain-separated SHA-256 (`sha2`), Ed25519 imza/doğrulama (`ed25519-dalek`), OS CSPRNG (`OsRng`), maskeli `KeyPair::fmt` Debug çıktısı.
- **İç Bağımlılıklar:** `kyrax-types`.
- **Hata Yönetimi:** `CryptoError` (`InvalidPublicKey`, `SignatureVerificationFailed`).
- **Güvenlik Kuralı:** Private key hiçbir zaman loglara veya açık yapılandırmaya yazılmaz.
- **Testler:** `domain_separation_changes_digest`, `ed25519_sign_and_verify_roundtrip`, `keypair_debug_redacts_secret`.
