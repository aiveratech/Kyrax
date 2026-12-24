# kyrax-network

Taşıyıcıdan bağımsız P2P ağ arayüzü.

- **Sorumluluk:** `PeerId`, `NetworkMessage` zarfları, `RateLimitPolicy` (2 MiB hard frame cap), `validate_frame_size`, `PeerNetwork` trait.
- **İç Bağımlılıklar:** `kyrax-types`.
- **Hata Yönetimi:** `NetworkError` (`PayloadTooLarge`, `ChainIdMismatch`, `RateLimited`).
- **Testler:** `enforces_max_payload_frame_size`.
