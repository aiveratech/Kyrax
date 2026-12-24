# KYRAX Phase 2 — Protocol Research Raporu

- **Tarih:** 2026-12-24
- **Aşama:** Phase 2 — Protocol Research

## Tamamlanan Çıktılar

1. **Konsensüs Tasarım Spesifikasyonu (`research/consensus/phase-2-design-specification.md`):** Master Prompt'taki 10 zorunlu tasarım sorusunun teknik yanıt taslağı ve `Safety` / `QuorumIntersection` invariant tanımları yazıldı.
2. **ADR-0004 (`docs/adr/ADR-0004-consensus-locked-quorum-draft.md`):** Kilitli blok (locked-block) kuralı ve `EquivocationEvidence` tasarım kararı kayıt altına alındı.
3. **Rust Prototip Genişletmeleri:**
   - `kyrax-consensus`: `ConsensusRoundState`, `EquivocationEvidence`, `select_proposer_round_robin`, vote tally ve locked-block safety kontrolü eklendi.
   - `kyrax-ledger`: `MerkleProof`, `generate_merkle_proof` ve `verify_merkle_proof` (domain-separated second-preimage korumalı) eklendi.
4. **Web Portal Yükseltmesi:**
   - Konsensüs Laboratuvarı'na adım adım **Durum Makinesi Simülasyonu** ve **10 Tasarım Sorusu** araştırma sekmesi eklendi.
   - Geliştirici Portalı'na gerçek tarayıcı içi Web Crypto SHA-256 kullanan etkileşimli **Merkle Kanıt & Nonce Tekrar Koruma Laboratuvarı** eklendi (açıkça `SIMÜLASYON / EĞİTİM ARACI` etiketli).

## Doğrulama ve Sınırlamalar

- Web tarafında `tsc --noEmit` ve `vite build` ile canlı `/api/v1/*` uç noktaları doğrulandı.
- Bu ortamda `rustc` / `cargo` bulunmadığından Rust unit testleri CI (`GitHub Actions`) veya Rust 1.80+ ortamında çalıştırılmalıdır.
- Konsensüs algoritması hâlâ **araştırma prototipidir**; formal model checking (TLA+) ve adversarial çoklu düğüm testleri henüz tamamlanmamıştır.
