# RFC-0001: BLS12-381 Aggregated Quorum Certificates & Compact `NewView` (`O(n)`)

- **Durum:** Taslak (Önerilen Protokol Yükseltmesi — `KYX-005` & `KYX-006`)
- **Hedef Crate:** `kyrax-consensus` (`src/compact_qc.rs`)
- **Hedef Protokol Sürümü:** `PROTOCOL_VERSION = 3` (mevcut: `2`)

## 1. Problem

Mevcut `kyrax-consensus` tasarımında (`view_change.rs:199-206`):
- `QuorumCertificate`, her oy için tam `SignedConsensusVote` (`~208 B`: `chain_id`, `height`, `round`, `phase`, `block_hash`, `voter`, Ed25519 pubkey + 64B imza) taşır.
- `SignedNewView`, $q = \lfloor 2n/3 \rfloor + 1$ adet `SignedViewChange` gömer ve her biri kendi içinde tam bir `Prepare QC` taşıyabilir.
- Sonuç olarak **`NewView` boyutu $O(n^2)$** büyür ve `KYRAX`'ın **2 MiB çerçeve sınırını** 250 validator civarında aşarak konsensüsü kilitler.
- Ayrıca `QuorumCertificate::verify` (`lib.rs:467-503`), bilinen equivocation kanıtlarını (`excluded_equivocators`) dikkate almamaktadır (`KYX-005`).

## 2. Önerilen Çözüm

### 2.1 Kriptografik Standart (Özel Kripto Yok)
- Hesaplar, işlemler ve P2P kimliği için **Ed25519 korunur**.
- Yalnızca validator konsensüs oyları için denetlenmiş **`blst` (BLS12-381, `min_sig` modu)** kullanılır:
  - Sıkıştırılmış imza: **48 byte** (sabit).
  - Domain Separation Tags:
    - `DST_BLS_VOTE_V1 = "BLS_SIG_BLS12381G1_XMD:SHA-256_SSWU_RO_KYRAX_VOTE_V1_"`
    - `DST_BLS_VIEW_CHANGE_V1 = "BLS_SIG_BLS12381G1_XMD:SHA-256_SSWU_RO_KYRAX_VC_V1_"`
  - **Rogue-Key Koruması:** Validator genesis/kayıt aşamasında BLS açık anahtarı için **Proof of Possession (PoP)** zorunludur.

### 2.2 Yeni Veri Yapıları (`crates/kyrax-consensus/src/compact_qc.rs`)
1. `SignerBitmap`: Sıralı aktif validator kümesi üzerinde bit-paketli imza kümesi ($\lceil n/8 \rceil$ byte). Kullanılmayan trailing bit'ler `validate_canonical()` ile reddedilir.
2. `AggregatedQuorumCertificate`: `Vec<SignedConsensusVote>` yerine tek **48 byte** toplu imza + `SignerBitmap`. `verify(...)` metodu `excluded_equivocators` kümesini otomatik olarak oy ağırlığı hesabından düşer (`KYX-005` düzeltmesi).
3. `CompactNewViewMessage`: İçinde $q$ adet tam `QC` yerine en fazla **1 adet** doğrulanmış `selected_qc` ve $q$ adet hafif `CompactViewChangeRef` (`validator_index`, `highest_qc_round`, `highest_qc_hash`) taşır.

## 3. Teorik Boyut Karşılaştırması

| Validator (`N`) | Quorum (`Q`) | Mevcut `QC` | BLS `QC` | Mevcut `NewView` | Kompakt `NewView` | Küçülme |
|---:|---:|---:|---:|---:|---:|---:|
| 4 | 3 | 712 B | 129 B | 3.5 KiB | 354 B | **10.1×** |
| 21 | 15 | 3.1 KiB | 131 B | 53.1 KiB | 550 B | **98.9×** |
| 50 | 34 | 7.0 KiB | 135 B | 251.4 KiB | 862 B | **298.6×** |
| 100 | 67 | 13.7 KiB | 141 B | 944.2 KiB | 1.4 KiB | **689.7×** |
| 250 | 167 | 34.0 KiB | 160 B | **5.61 MiB** (2 MiB aşar!) | 3.0 KiB | **1,935.3×** |
| 500 | 334 | 67.9 KiB | 191 B | **22.29 MiB** (11× aşar!) | 5.6 KiB | **4,047.1×** |

*Not: Bu tablo sabit bincode alan boyutlarından üretilen teorik wire-size hesabıdır; canlı ağ benchmark'ı değildir.*

## 4. Geçiş Planı (Geriye Uyumlu)

1. `compact_qc` modülü mevcut Ed25519 `QuorumCertificate` / `SignedNewView` tiplerini kırmadan yan yana eklenir.
2. `blst` bağımlılığı ve PoP doğrulayıcısı `kyrax-cryptography` içinde opsiyonel `bls-qc` Cargo feature'ı arkasına eklenir.
3. Canlı düğüm (`kyrax-node`) geçişinde `PROTOCOL_VERSION` değeri `2 -> 3` olarak artırılır (koordineli devnet yeniden başlatması).
4. Stres testleri: 4, 21, 50, 100, 250 ve 500 validator ile gerçek CPU doğrulama süresi ve bant genişliği ölçümü yapılır.

## 5. Güvenlik ve uygulama durumu

- Bu RFC, `compact_qc` modülü ve opsiyonel `bls-qc` feature'ı (`crates/kyrax-cryptography/src/bls.rs` + `RegistryBlsVerifier`) araştırma/prototip kapsamındadır; mevcut Ed25519 tabanlı QC ve NewView akışına henüz bağlanmış değildir.
- `blst` bağımlılığı `Cargo.toml` içinde opsiyonel olarak tanımlanmıştır; `Cargo.lock` güncellemesi ve gerçek `cargo test --workspace --all-features` doğrulaması Rust araç zinciri bulunan ortamda yapılmalıdır.
- Canlı düğümde BLS anahtar kaydı, wire-protocol sürüm geçişi (`PROTOCOL_VERSION = 3`) ve gerçek 4–500 validator benchmark tamamlanmadan bu tipler üretim konsensüsünde kullanılmamalıdır.
- Bu RFC tek başına `KYX-005` / `KYX-006` bulgularının üretim düzeyinde kapatıldığını kanıtlamaz.
