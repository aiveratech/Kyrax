# ADR-0005: Deterministik Yürütme ve State Veri Yapısı Araştırması

- **Tarih:** 2026-12-24
- **Durum:** Kabul Edildi (Phase 3 Core Engine Prototip)

## Bağlam

KYRAX Ledger, tüm dürüst doğrulayıcıların aynı geçerli girdi kümesinden bit-düzeyinde aynı `state_root` özetini üretmesini zorunlu kılar.

## Veri Yapısı Karşılaştırması

| Yapı | Kanıt Boyutu | Güncelleme Maliyeti | Karmaşıklık | KYRAX Değerlendirmesi |
| :--- | :--- | :--- | :--- | :--- |
| Sıralı `BTreeMap` + doğrusal özet | Doğrusal (tüm durum) | `O(n)` root yeniden hesabı | Çok düşük | **Phase 3 prototip** — determinizm testleri için ideal; büyük durumda yavaş. |
| Binary Sparse Merkle Tree (SMT) | `O(log N)` | `O(log N)` | Orta | **Birincil aday** — hafif istemci ve eksiklik (non-inclusion) kanıtı destekler. |
| Merkle Patricia Trie (MPT) | `O(log N)` (yüksek faktör) | `O(log N)` | Yüksek | Disk rastgele I/O yükü nedeniyle alternatifler kıyaslanmalıdır. |
| Verkle / Vektor Commitment | Sabit / çok küçük | Yüksek kripto maliyeti | Çok yüksek | Gelecek araştırma konusu; standart/denetim olgunluğu bekleniyor. |

## Karar

Phase 3 prototipinde doğruluk ve tekrarlanabilirlik için deterministik `BTreeMap<Address, AccountState>` + domain-separated SHA-256 kullanılır. Gerçek performans benchmarkları (Phase 3 sonu / Phase 5) tamamlandığında üretim state trie seçimi ayrı bir ADR ile kesinleştirilecektir.

## Yürütme Kuralları

- Aynı `tx_list` her düğümde aynı sırayla işlenir.
- Aritmetik taşmalar (`checked_add` / `checked_sub`) mutlaka hata döndürür.
- Geçersiz bir işlem (imza, `chain_id`, `nonce`, yetersiz bakiye) atomik olarak reddedilir ve blok içi durum tutarlılığı bozulmaz.
