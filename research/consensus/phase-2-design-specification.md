# KYRAX Konsensüs Protokolü — 10 Temel Tasarım Sorusu ve Yanıt Taslağı (Phase 2)

**Durum:** Araştırma ve Prototip Taslağı (Formal ispat ve adversarial testler tamamlanmadan üretimde kullanılmaz.)

| # | Tasarım Sorusu | Phase 2 Taslak Yaklaşımı | Açık Araştırma Alanı |
| :--- | :--- | :--- | :--- |
| 1 | Validator seçimi nasıl yapılacak? | Aktif oy gücüne dayalı deterministik ağırlıklı rotasyon (VRF entegrasyonu kıyaslamaya açık). | Stake merkezileşmesi ve öngörülebilir lider hedefleme (DoS) riski. |
| 2 | Blok önerme mekanizması nasıl çalışacak? | Seçilen önerici geçerli işlemleri sıralayıp `transactions_root` ve `state_root` hesaplayarak `BlockHeader` yayınlar. | İşlem sansürüne karşı çoklu önerici / havuz paylaşımı. |
| 3 | Blok doğrulama nasıl yapılacak? | Yapısal kontrol (`parent_hash`, `height`, Merkle kökü) + deterministik `BTreeMap` yürütmesi + imza doğrulama. | Paralel yürütme ve doğrulama maliyeti kıyaslaması. |
| 4 | Finality nasıl sağlanacak? | `Prepare` → `PreCommit` → `Commit` aşamalarında strict supermajority (`Q = floor(2W/3) + 1`) sertifikası. | Pipeline latency optimizasyonu. |
| 5 | Ağ bölünmelerinde sistem nasıl davranacak? | Safety > Liveness: `Q` oy gücüne ulaşamayan hiçbir alt bölüm finality üretemez; çatallanma önlenir. | Bölünme sonrası hızlı yeniden senkronizasyon süresi. |
| 6 | Byzantine validator davranışları nasıl ele alınacak? | `EquivocationEvidence` ile çifte imza kanıtlanır; düğüm lokal olarak `HaltedEquivocationGuard` / izole duruma alınır. | Ceza/slashing ekonomik katsayısı (Ekonomi araştırmasında açık). |
| 7 | Çift harcama nasıl engellenecek? | İki quorum kümesinin en az bir dürüst düğümde kesişimi + hesap bazlı katı artan `nonce`. | Çapraz shard/katman olmadığı sürece tekil deterministik sıra yeterlidir. |
| 8 | Validator çevrimdışı olduğunda ne olacak? | `f < W/3` olduğu sürece kalan `> 2/3` aktif güç blok üretmeye devam eder; zaman aşımında round ilerler. | Uzun süreli downtime için hafif ceza ve yeniden katılım eşiği. |
| 9 | Kötü niyetli validator'lar nasıl tespit edilecek? | İmza doğrulama, `SigningWatermark` yüksek filigranı ve ağ genelinde paylaşılan eşzamanlı oy çakışması taraması. | Düşük oranlı sessiz davranış (omission fault) tespiti. |
| 10 | Güvenlik ve performans dengesi nasıl kurulacak? | Önce güvenlik invariants (safety/finality) doğrulanır; ardından imza toplama ve mesaj yayılımı optimize edilir. | Validator sayısı ölçeklendiğinde `O(n²)` vs `O(n)` lider agregasyonu. |

## Formal İskelet (Durum Geçişleri)

```text
STATE(h, r) := { phase: Propose | Prepare | PreCommit | Commit | Decided,
                 locked_hash: Option<Hash256>,
                 locked_round: Option<Round>,
                 prepare_votes: Map<Address, Hash256>,
                 precommit_votes: Map<Address, Hash256>,
                 commit_votes: Map<Address, Hash256>,
                 evidence: Vec<EquivocationEvidence> }

INVARIANT Safety:
  ∀ h, ∀ honest u, v:
    decided(u, h) = Some(H1) ∧ decided(v, h) = Some(H2)  ⟹  H1 = H2

INVARIANT QuorumIntersection:
  |Q1| ≥ ⌊2W/3⌋ + 1 ∧ |Q2| ≥ ⌊2W/3⌋ + 1  ⟹  power(Q1 ∩ Q2) > W/3 > f
```
