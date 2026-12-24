# KYRAX Konsensüs Karşılaştırmalı Araştırması

**Durum:** Phase 1/2 — Araştırma Taslağı (Özgün algoritma henüz üretim için kanıtlanmamıştır)

| Protokol Ailesi | Ağ Modeli | Finality | Fault Tolerance | Mesaj Karmaşıklığı | Ana Ticaret Alanı (Trade-off) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Nakamoto Consensus (PoW) | Senkron / Kısmi | Olasılıksal | `< %50` hash gücü | `O(n)` yayılım | Yüksek enerji, yavaş kesinleşme; yüksek permissionless direnç |
| Classical PoS (Chain-based) | Kısmi senkron | Olasılıksal / hibrit | Genelde `< 1/3` stake | Değişken | Nothing-at-stake ve long-range saldırıları için ek mekanizma gerektirir |
| Tendermint / CometBFT | Kısmi senkron | Deterministik (1 blok) | `f < n/3` | `O(n²)` | Düşük gecikme ve güçlü safety; validator sayısında bant genişliği sınırı |
| HotStuff | Kısmi senkron | Deterministik (pipeline) | `f < n/3` | `O(n)` lider üzerinden | Lider darboğazı ve view-change gecikmesi dikkatli yönetilmelidir |
| Avalanche Ailesi | Metastable / Örnekleme | Yüksek olasılıklı hızlı | Ağ/örnekleme parametreli | `O(k log n)` | Güvenlik varsayımları klasik BFT'den farklıdır; adversariyal analiz hassastır |
| Genel BFT Ailesi | Senkron / Kısmi senkron | Deterministik | `f < n/3` (kısmi senkron) | `O(n)` – `O(n²)` | Ağ bölünmelerinde safety > liveness önceliği |

## Açık Tasarım Soruları

1. Validator seçimi ve rotasyonu (ağırlıklı rastgelelik + VRF araştırması)
2. Blok önerme mekanizması ve lider sansürüne karşı koruma
3. Blok doğrulama ve deterministik durum kontrolü
4. Deterministik finality süresi ve ağ gecikmesi toleransı
5. Ağ bölünmesi (partition) sırasında çatallanma engelleme
6. Byzantine equivocation tespiti ve kanıt yayılımı
7. Çift harcama engelleme (quorum kesişim garantisi)
8. Çevrimdışı validator toleransı ve yeniden senkronizasyon
9. Kötü niyetli validator tespit/izolasyon kriterleri
10. Güvenlik vs. gecikme/ölçeklenebilirlik dengesi
