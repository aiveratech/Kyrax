# KYRAX Performans Benchmark Planı

Gerçek Rust 1.80+ ortamında ölçülecek metrikler:

1. **Merkle vs Sparse Merkle Tree:** 1.000 / 10.000 / 100.000 hesapta kök güncelleme ve kanıt üretim süresi.
2. **Storage Motoru Karşılaştırması:** RocksDB vs `redb` sıralı/rastgele yazma ve disk okuma gecikmesi.
3. **İmza Doğrulama:** Ed25519 tekil vs batch doğrulama verimi (`tx/sn`).
4. **Konsensüs Gecikmesi:** `n = 4, 7, 16, 32` doğrulayıcı kümesinde blok finality süresi (`p50 / p95 / p99`).
5. **P2P Yayılım:** 1 MiB blok propagasyon gecikmesi ve bant genişliği tüketimi.
