# kyrax-storage

Depolama motorundan bağımsız KV soyutlaması.

- **Sorumluluk:** `StorageBackend` trait, `StorageNamespace`, atomik `BatchOp`, `put_block_meta`, `get_latest_height`, test amaçlı `InMemoryStorage`.
- **İç Bağımlılıklar:** Yok.
- **Hata Yönetimi:** `StorageError` (`Io`, `Corruption`).
- **Testler:** `batch_put_and_delete_isolate_namespaces`, `block_meta_roundtrip_stores_height_and_root`.
