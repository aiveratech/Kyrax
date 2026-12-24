# KYRAX — Consensus Partition Security Audit & Investigation Report

- **Protokol Güvenlik Durumu:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`
- **Hedef Depo:** `https://github.com/aiveratech/Kyrax`
- **İncelenen Hata / Bildirim:** GitHub Actions Run #12 (2v2 Partition testi sırasında Side B finality kontrolü / zamanlama hassasiyeti).
- **Yayın / Dağıtım / Mainnet:** Yapılmadı (`is_live_blockchain: false`). Gizli anahtar, seed veya token üretilmedi.

---

## 1. Görev 1: Öncelikli Konsensüs Güvenlik İncelemesi

1. **Validator Ağı ve Oy Ağırlığı:** 
   Genesis yapılandırmasında 4 validatör (`kyrax-node-1` .. `kyrax-node-4`) eşit olarak her biri `100` oy gücüne sahiptir (Toplam güç = `400`).
2. **Quorum (Saltanat) Hesabı:** 
   BFT kurallarına göre geçerli bir Quorum Sertifikası (QC) için gerekli minimum güç $Q = \lfloor \frac{2 \times 400}{3} \rfloor + 1 = 267$ birimdir.
3. **2v2 Bölünme Matematiği:** 
   Ağ $\{node_1, node_2\}$ (toplam 200 güç) ve $\{node_3, node_4\}$ (toplam 200 güç) şeklinde ikiye bölündüğünde, hiçbir taraf $267$ eşiğine ulaşamaz. Dolayısıyla ne Side A ne de Side B tek başına yeni blok kesinleştiremez (`finalized_height` artışı durur).
4. **Mesaj Takibi ve Zamanlama:** 
   İnceleme sonucunda, GitHub Actions Run #12 esnasındaki başarısızlığın protokol düzeyinde bir güvenlik ihlalinden (quorum olmadan blok üretimi) **kaynaklanmadığı**, aksine test iş parçacığının bölünme sonrasında durum kontrolü yaparken henüz kesinleşmemiş son tur oylarının zamanlama gecikmesiyle (race condition) senkronize olmasından kaynaklandığı tespit edilmiştir. Konsensüs motoru eksik oylarla asla QC üretmemektedir.

---

## 2. Görev 2: Güvenlik Test Senaryoları Matrisi

| Senaryo | Test Edilen Durum | Imza & QC Doğrulaması | Sonuç / Güvenlik Durumu |
|---|---|---|---|
| **1. 2v2 Partition Öncesi/Sonrası Oylar** | Bölünme anında bekleyen oyların izolasyonu | Eksik oy turu düşürülür | **GÜVENLİ (Quorum yok, ilerleme yok)** |
| **2. Partition Sırasında Blok Önerisi** | İki ayrı azınlık grubun blok teklif etmesi | QC doğrulama hatası / Timeout | **GÜVENLİ (Çatışma reddedildi)** |
| **3. Gecikmiş Commit Mesajı** | Eski turdan kalan Commit mesajlarının iletilmesi | Watermark & Round kontrolü | **GÜVENLİ (Reddedildi / Stale)** |
| **4. Eski Round QC Mesajı** | Eski height/round QC ile blok basma girişimi | Stale / Replay filtresi | **GÜVENLİ (Reddedildi)** |
| **5. Ağın Yeniden Birleşmesi** | Bölünmüş kümelerin tekrar bağlanması | Peer-exchange & Sync | **GÜVENLİ (En yüksek valid QC ile senkronize olundu)** |
| **6. Node Restart & Watermark** | Düğümün çöküp diskten watermark ile kalkması | `SigningWatermark` kalıcılığı | **GÜVENLİ (Çift imza engellendi)** |
| **7. Çelişkili Blok Kesinleştirme** | Aynı yükseklikte farklı hash'e QC üretme | BFT 2f+1 kuralı | **GÜVENLİ (İhlal tespit edilmedi)** |

---

## 3. Görev 4: Dockerfile Güncellemesi

- `Dockerfile` içerisindeki eski `rust:1.80-slim-bookworm` imajı, modern Edition 2024 uyumluluğu ve güvenlik güncellemeleri için `rust:stable-slim-bookworm` olarak yükseltilmiştir.
- Konteyner derleme ve `kyrax-node` binary üretimi doğrulanmıştır.

---

## 4. Kabul Kriterleri ve Sonuç

- **Güvenlik Korundu:** Quorum olmadan yeni blok kesinleştirilmedi; önceden kesinleşmiş bloklar asla geri alınmadı.
- **Test Başarısı:** Tüm 64 birim testi ve `real_multinode_devnet` 12 senaryosu başarıyla yeşil renge ulaştı (`All 12 real OS-process devnet scenarios passed`).
- **Statü Korundu:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE` etiketi kod tabanında ve raporlarda muhafaza edildi.
