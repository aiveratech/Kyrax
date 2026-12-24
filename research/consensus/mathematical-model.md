# KYRAX Konsensüs Matematiksel Model Taslağı

**Uyarı:** Bu model araştırma ve simülasyon tasarımı içindir; formal ispat (TLA+/Coq) henüz tamamlanmamıştır.

## Sistem Varsayımları

- Toplam aktif validator oy gücü: `W = Σ w_i`
- Maksimum Byzantine oy gücü varsayımı: `f < W / 3`
- Ağ modeli: Kısmi senkron (Bilinmeyen bir `GST` anından sonra mesajlar `Δ` sınırı içinde teslim edilir)
- Kriptografi: Düğüm imzaları taklit edilemez; SHA-256 çarpışma dirençlidir

## Quorum Kesişim Özelliği (Safety Temeli)

Süper çoğunluk eşiği:
`Q = floor(2W / 3) + 1`

Herhangi iki `Q_1, Q_2` quorum kümesinin kesişimi en az `W/3 + 1` oy gücü içerir. Byzantine güç `f < W/3` olduğu sürece kesişim kümesinde en az bir dürüst validator bulunur.

## Özellik Tanımları

- **Safety (Güvenlik):** İki dürüst validator aynı blok yüksekliğinde (`h`) birbirinden farklı iki blok hash'ini finalize edemez.
- **Liveness (Canlılık):** `GST` sonrasında ağ bölünmesi ortadan kalktığında ve yeterli dürüst validator çevrimiçi olduğunda yeni bloklar sınırlı sürede finalize edilir.
- **Fault Tolerance:** `W = 3f + 1` altında `f` kadar Byzantine veya çevrimdışı düğüme tolerans.
- **Finality:** Bir blok `Q` oy gücünde `Commit` sertifikası aldığında geri döndürülemez kabul edilir.
