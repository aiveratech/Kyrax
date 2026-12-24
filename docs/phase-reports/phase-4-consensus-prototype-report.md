# KYRAX Phase 4 — Consensus Prototype ve Denetim Raporu

- **Tarih:** 2026-12-24
- **Aşama:** Phase 4 — Consensus Prototype (Araştırma Prototipi)

## Yapılan Kontrol Bulguları

- Tüm API uç noktaları (`blocks`, `blocks/1240`, `blocks/abc -> 400`, `transactions`, `validators`, `validators/kyx-val-01`, `validators/nope -> 404`) doğru HTTP durum kodları döndürdü.
- `scripts/verify-workspace.sh` kabuk sözdizimi doğrulamasından (`bash -n`) geçti.
- Rust crate'lerinde `todo!()`, `unimplemented!()`, `FIXME` veya üretim kodunda `unwrap()` bulunmadı.

## Eklenen Phase 4 Çıktıları

- `crates/kyrax-consensus/src/sim.rs`: Deterministik Byzantine / dropout test koşucusu ve iki birim testi (`finalizes_safely_with_one_byzantine_in_four_node_set`, `halts_finality_without_fork_when_quorum_cannot_be_reached`).
- `docs/adr/ADR-0006-adversarial-testing-and-devnet-boundary.md`: Phase 5 Local Devnet geçiş kriterleri.
- Web Portalı: **Etkileşimli Round Durum Makinesi Simülatörü** (`ConsensusRoundRunner.tsx`) — kullanıcıların `V1..V5` üzerinde manuel oy verip `locked_hash`, `finalized_hash` ve `EquivocationEvidence` üretimini canlı gözlemlemesini sağlar.

## Ortam Notu

- `tsc --noEmit`, `vite build` ve canlı `/api/v1/*` doğrulamaları başarıyla geçti.
- Bu ortamda `rustc`/`cargo` ve `docker` kurulu olmadığından Rust testleri GitHub Actions CI veya Rust 1.80+ ortamında çalıştırılmalıdır.
