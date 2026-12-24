# Güvenlik Politikası (SECURITY.md)

KYRAX henüz **Phase 1–7 mühendislik temeli ve araştırma** aşamasındadır. Bağımsız üçüncü taraf denetimi tamamlanmamıştır ve ağ **gerçek ekonomik değer taşıyan varlıklar için kullanılamaz**.

## Güvenlik Açığı Bildirimi

Tespit edilen güvenlik açıklarını kamuya açık issue açmadan doğrudan proje güvenlik ekibine (`aiverateknolojias@gmail.com`) bildirin. Lütfen raporda yeniden üretim adımları, etkilenen crate/uç nokta ve varsa önerilen düzeltmeyi paylaşın.

## Temel Kırmızı Çizgiler

- Özel anahtarlar, seed phrase veya API sırları hiçbir zaman depoya eklenmez.
- Özel/denetlenmemiş kriptografik algoritma yazılmaz (`ADR-0002`).
- Doğrulanmamış konsensüs algoritması üretim için güvenli ilan edilmez.
