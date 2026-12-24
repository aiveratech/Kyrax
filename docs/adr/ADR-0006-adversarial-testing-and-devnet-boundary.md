# ADR-0006: Adversariyal Konsensüs Simülasyonu ve Local Devnet Geçiş Kriterleri

- **Tarih:** 2026-12-24
- **Durum:** Kabul Edildi (Phase 4 Prototip)

## Bağlam

Phase 5 (Çoklu düğüm Local Devnet) öncesinde, konsensüs durum makinesinin ağ soketi olmadan deterministik olarak sınanması gerekmektedir.

## Karar

`kyrax-consensus::sim` modülü tek bir yükseklik/tur için çevrimdışı düğüm sayısı (`offline_count`) ve kötü niyetli equivocation sayısı (`byzantine_count`) parametreleriyle `Safety` özelliğini doğrular.

## Phase 5 Devnet Geçiş Kapısı (Gate Criteria)

1. `cargo fmt`, `cargo clippy -D warnings` ve `cargo test --workspace` CI üzerinde hatasız geçmelidir.
2. `f < n/3` altındaki tüm simülasyonlarda `finalized_hash == Some(honest_block)` ve `equivocation_evidence_count >= 1` doğrulanmalıdır.
3. Quorum sağlanamayan (`online < Q`) senaryolarda çatallanma olmadan `finalized_hash == None` beklenir.
4. Gerçek ekonomik değer taşıyan hiçbir varlık, bağımsız denetim ve formal model checking tamamlanmadan ağa alınmaz.
