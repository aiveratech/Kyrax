# kyrax-node

Tüm KYRAX modüllerini birleştiren düğüm kompozisyon kökü ve CLI ikili dosyası.

- **Sorumluluk:** `NodeConfig` (gizli anahtarsız), `GenesisConfig::validate()` (`n >= 4` BFT devnet kontrolü), `src/main.rs` CLI giriş noktası.
- **İç Bağımlılıklar:** Diğer 9 workspace crate.
- **Testler:** `lib.rs` birim testleri + `tests/end_to_end.rs` tam yığın entegrasyon testi.
