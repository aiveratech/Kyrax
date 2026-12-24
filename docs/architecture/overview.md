# KYRAX — Sistem Mimarisi Özeti

KYRAX, çekirdek yürütme ve konsensüs mantığını ağ, depolama ve API katmanlarından ayıran modüler bir Layer 1 mimarisi kullanır.

## Bağımlılık Yönü (DAG)

```
kyrax-types
  ├── kyrax-cryptography
  │     └── kyrax-core
  │           ├── kyrax-execution
  │           │     └── kyrax-ledger
  │           └── kyrax-consensus
  │                 └── kyrax-validator
  └── kyrax-network
kyrax-storage (bağımsız depolama soyutlaması)
kyrax-node (tüm modülleri birleştiren kompozisyon kökü)
```

Web Developer Portal ve Block Explorer doğrudan çekirdeğe bağlanmaz; `/api/v1/*` sürümlemeli arayüzü üzerinden haberleşir.
