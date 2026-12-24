# KYRAX Fuzz Testing & Property-Based Test Planı

`cargo-fuzz` ve `proptest` ile Rust 1.80+ CI ortamında koşturulacak öncelikli hedefler:

1. **`fuzz_tx_deserialize`** (`kyrax-core`): Rastgele bayt dizileriyle `bincode::deserialize::<SignedTransaction>` — panik veya OOM olmamalıdır.
2. **`fuzz_frame_guard`** (`kyrax-network`): Büyük veya sınır dışı çerçeve uzunluklarının `validate_frame_size` tarafından deterministik reddedilmesi.
3. **`fuzz_execution_batch`** (`kyrax-execution`): Rastgele bakiye/nonce/self-transfer/overflow dizilerinde toplam arz korunumu (ücretler dahil taşmasız muhasebe) ve paniksiz reddetme.
4. **`prop_merkle_proof`** (`kyrax-ledger`): Her `1..=64` yaprak kümesi için her indeksin kanıtı doğrulanmalı ve 1 bit değiştirildiğinde reddedilmelidir.
5. **`prop_consensus_safety`** (`kyrax-consensus`): `f < n/3` altındaki tüm rastgele çevrimdışı/equivocation kombinasyonlarında çatallanma oluşmamalıdır.
