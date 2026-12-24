# ADR-0004: KYRAX Konsensüs Prototip Taslağı (Kilitli Quorum & İki Aşamalı Finality)

- **Tarih:** 2026-12-24
- **Durum:** Taslak — Araştırma ve Simülasyon (Üretim için doğrulanmadı)

## Bağlam

Phase 1 kapsamında temel BFT quorum eşiği (`Q = floor(2W/3) + 1`) ve equivocation tespiti tanımlanmıştı. Phase 2'de özgün konsensüs algoritmamızın **safety (güvenlik)** ve **liveness (canlılık)** gereksinimlerini karşılayacak durum makinesi taslağı belirlenmektedir.

## Karar (Prototip Hipotezi)

1. **Kilitli Blok Kuralı (Locked Block Rule):** Bir doğrulayıcı bir blok önerisi için `Q` oy gücünde `Prepare` sertifikası gördüğünde o bloğa kilitlenir (`locked_block`). Daha yüksek bir round sertifikası görmeden aynı yükseklikte farklı bir bloğa `PreCommit` / `Commit` oyu veremez.
2. **Proposer Seçimi:** Round başına deterministik ağırlıklı rotasyon `(height + round)` tabanlı araştırma modeliyle başlar; ileride VRF tabanlı öngörülemez seçim ile kıyaslanacaktır.
3. **Equivocation Kanıtı (Evidence):** Aynı `(height, round, phase)` için iki farklı `block_hash` imzalayan doğrulayıcı çift-oy kanıtı (`EquivocationEvidence`) üretilerek aktif oy kümesinden izole edilir.
4. **Ağ Bölünmesi Davranışı:** Safety > Liveness ilkesi uygulanır; `Q` eşiğine ulaşamayan hiçbir alt bölüm bloğu finalize edemez.

## Açık Riskler ve Doğrulama Gereksinimi

- Lider sansürü ve uzun süreli asenkroni altında round senkronizasyonu formal olarak (TLA+ / model checking) henüz ispatlanmamıştır.
- Gerçek ağ gecikme dağılımları Phase 4–5 çoklu düğüm testlerinde ölçülecektir.
