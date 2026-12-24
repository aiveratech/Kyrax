# kyrax-consensus

**Uyarı:** Bu crate araştırma prototipidir (`RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`). Gerçek ekonomik değer taşıyan ağlarda kullanılamaz.

- **Sorumluluk:** `ConsensusEngine` trait, `QuorumModel` (`n >= 3f+1`), `ConsensusRoundState` kilitli blok kuralı, `EquivocationEvidence`, `sim::run_height_simulation`.
- **İç Bağımlılıklar:** `kyrax-types`, `kyrax-cryptography`, `kyrax-core`.
- **Hata Yönetimi:** `ConsensusError`.
- **Testler:** `lib.rs` (4 test) ve `sim.rs` (2 test).
