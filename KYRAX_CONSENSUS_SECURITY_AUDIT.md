# KYRAX — CONSENSUS SECURITY AUDIT / PHASE 1

**Depo:** `https://github.com/aiveratech/Kyrax`  
**Denetim Kapsamı:** `crates/kyrax-consensus/`, `crates/kyrax-cryptography/`, `crates/kyrax-core/`, `crates/kyrax-validator/`, `crates/kyrax-network/`, `crates/kyrax-node/` (çapraz referans olarak `crates/kyrax-storage/` ve `crates/kyrax-types/`)  
**Denetim Türü:** Yalnızca okuma amaçlı statik güvenlik denetimi (hiçbir kaynak dosyada değişiklik yapılmamıştır)  
**Durum:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`  
**Tarih:** 2026-12-24  

---

## 1. Yönetici Özeti

KYRAX Rust workspace’inin temel mimarisi (crate sınırları, `sha2` ve `ed25519-dalek` gibi denetlenmiş kriptografik kütüphanelerin kullanımı, `KeyPair` için maskelenmiş `Debug` çıktısı, `TransactionPayload` için alan ayrımı/domain separation ve `CONSENSUS_MATURITY_STATUS` güvenlik bayrağı) doğru yönde kurgulanmıştır.

Bununla birlikte mevcut konsensüs uygulaması **yalnızca tek turluk bir araştırma simülasyonudur** ve gerçek bir BFT konsensüs motorunun temel güvenlik garantilerini henüz sağlamamaktadır. Denetimde:

- **4 Kritik**,
- **4 Yüksek**,
- **2 Orta**,
- **2 Düşük / Bilgilendirici**

bulgu ile **doğrulanmış kod kusurları** ve **henüz uygulanmamış mimari katmanlar** net biçimde ayrıştırılarak belgelenmiştir. Hiçbir kanıtlanmamış davranış doğrulanmış açık gibi sunulmamış, mevcut çalışan testler veya kriptografik standartlar değiştirilmemiştir.

> **Kesin Değerlendirme:** Mevcut `kyrax-consensus`, `kyrax-validator`, `kyrax-network` ve `kyrax-node` kodu **Mainnet veya gerçek ekonomik değer taşıyan hiçbir ağ için uygun değildir**.

### Özet Bulgu Tablosu (Faz C/D Entegrasyon ve Doğrulama Sonrası)

| ID | Önem | Tür | Başlık | İlgili Denetim Başlığı | Güncel Durum |
|---|---|---|---|---|---|
| KYRAX-AUD-001 | **Kritik** | Doğrulanmış Kod Bulgusu | `ConsensusVote` kriptografik imza, açık anahtar ve `chain_id` doğrulaması içermiyor | 1 | **Tamamlandı (Faz A)** |
| KYRAX-AUD-002 | **Kritik** | Doğrulanmış Kod Bulgusu | `PreCommit` quorum olmadan ve hatta `Prepare` olmadan `Commit` finalization mümkün | 2, 3 | **Tamamlandı (Faz B)** |
| KYRAX-AUD-003 | **Kritik** | Mimari Eksiklik | Node yeniden başlatıldığında konsensüs durumu ve `SigningWatermark` kalıcı olarak geri yüklenmiyor | 9 | **Kısmen Tamamlandı** (`KeyManager`, `0o600` atomik/yedeklemeli `FileKeyManager`, `HsmProvider`/`ExternalHsmKeyManager` arayüzü, `bootstrap_node_with_hsm` fail-closed üretim reddi, `AtomicFileStorage` ve restart/bozulma testleri tamam; **gerçek donanım HSM/KMS sürücüsü ve RocksDB/redb açık**) |
| KYRAX-AUD-004 | **Kritik** | Doğrulanmış Kod Bulgusu | `supermajority_threshold` içinde `u64::saturating_mul(2)` ve unchecked `.sum()` nedeniyle quorum eşiği bozulabiliyor | 6 | **Tamamlandı (Faz A)** |
| KYRAX-AUD-005 | **Yüksek** | Doğrulanmış Kod Bulgusu | `Prepare → PreCommit → Commit` aşama geçişleri ve `PreCommit` durumu uygulanmıyor | 2 | **Tamamlandı (Faz B)** |
| KYRAX-AUD-006 | **Yüksek** | Mimari Eksiklik | Round değişimi (`ViewChange` / `NewView`) ve turlar arası `locked_hash` taşınması yok | 4 | **Kısmen Tamamlandı** (`QuorumCertificate`, `SignedViewChange`, `SignedNewView`, `RoundTimeoutDriver`, `HeightConsensusState::apply_new_view` ve matematiksel kilit değişim değişmezi uygulandı ve test edildi; **canlı ağ event-loop orkestrasyonu ve resmi ispat açık**) |
| KYRAX-AUD-007 | **Yüksek** | Doğrulanmış Kod Bulgusu | `ValidatorNode::safe_sign_proposal_digest` alan ayrımı, `chain_id`, `height`, `round` ve `VotePhase` olmadan ham hash imzalıyor | 1, 7 | **Tamamlandı (Faz A)** |
| KYRAX-AUD-008 | **Yüksek** | Doğrulanmış Kod Bulgusu | `EquivocationEvidence` kriptografik olarak doğrulanamıyor, tekilleştirilmiyor/sınırlanmıyor ve çatışmalı ilk oy haritada kalıyor | 5 | **Tamamlandı (Faz B)** |
| KYRAX-AUD-009 | **Orta** | Doğrulanmış Kod Bulgusu | `QuorumModel` içinde mükerrer doğrulayıcı adresleri `total_active_power` ile `active_power_of` arasında tutarsızlık yaratıyor | 6 | **Tamamlandı (Faz A)** |
| KYRAX-AUD-010 | **Orta** | Doğrulanmış Kod Bulgusu | Kilitlenme öncesinde aynı validator aynı `(height, round)` içinde farklı fazlarda farklı hash’lere oy verebiliyor | 7 | **Tamamlandı (Faz B)** |
| KYRAX-AUD-011 | **Düşük / Mimari** | Mimari Eksiklik | P2P ağ katmanında konsensüs mesajı, rate-limit uygulaması, timeout sürücüsü ve sırasız mesaj tamponu henüz yok | 8 | **Kısmen Tamamlandı** (TCP + `Noise_XX_25519_ChaChaPoly_SHA256` karşılıklı kimlik doğrulamalı transport, `chain_id`/sürüm kontrolü, `decode_frame_header`, `ReplayCache`, `PeerRateLimiter` ve `FutureMessageBuffer` loopback async testlerinden geçti; **Kademlia keşfi, NAT geçişi ve çok sunuculu WAN testi açık**) |
| KYRAX-AUD-012 | **Bilgilendirici** | Doğrulanmış Gözlem | `GenesisConfig::validate` adres biçimini/uzunluğunu ve toplam oy gücü taşmasını doğrulamıyor; `serde_sig` ön-sınırsız `Vec<u8>` ayırıyor | 6, 8 | **Tamamlandı (Faz D)** (`GenesisConfig` + sabit-boyut `SigVisitor` ve bozuk girdi testleri) |

### Güncel Durum Özeti (Tamamlanan / Kısmen Tamamlanan / Açık)
- **Tamamlananlar:** `AUD-001`, `AUD-002`, `AUD-004`, `AUD-005`, `AUD-007`, `AUD-008`, `AUD-009`, `AUD-010`, `AUD-012`.
- **Kısmen Tamamlananlar:**
  - `AUD-003`: `KeyManager` trait, `EphemeralKeyManager`, `FileKeyManager` (`KYXKEY01`, SHA-256 checksum, Unix `0o600`, atomik yazma, yedekleme), `HsmProvider`/`ExternalHsmKeyManager` arayüzü ve `bootstrap_node_with_hsm` fail-closed üretim koruması eklendi ve test edildi. **Açık:** gerçek bulut/donanım HSM sürücüsü ve yüksek hacimli RocksDB/redb motoru.
  - `AUD-006`: `SignedViewChange`, `SignedNewView`, `RoundTimeoutDriver` ve `HeightConsensusState::apply_new_view` eklendi ve kötü niyetli proposer / gizli kilit / eski QC / sahte QC testleriyle doğrulandı. **Açık:** canlı P2P döngüsünde otomatik çok turlu `ViewChange` orkestrasyonu ve resmi matematiksel doğrulama.
  - `AUD-011`: `crates/kyrax-network/src/transport.rs` ile `Noise_XX_25519_ChaChaPoly_SHA256` tabanlı şifreli TCP transport, `ReplayCache`, zaman aşımı, `decode_frame_header` ve `chain_id` doğrulaması uygulandı; loopback async testleri geçti. **Açık:** Kademlia peer discovery, NAT geçişi ve çok sunuculu WAN testi.
- **Doğrulanan Test Paketi:** `cargo test --workspace --all-features` — **57 passed; 0 failed; 0 ignored**.
- **Açık Kalan Dış Doğrulamalar:** `cargo-fuzz` koşumu (`fuzz/` hedefleri eklendi, bu ortamda çalıştırılmadı), Docker Compose 4 düğümlü koşum (bu ortamda `docker` yok), çok sunuculu WAN testi ve bağımsız dış güvenlik denetimi. Ayrıntılar için `KYRAX_PHASE_C_D_IMPLEMENTATION_REPORT.md` dosyasına bakınız.

---

## 2. Denetim Başlıklarına Göre Hızlı Yanıtlar

| # | Denetim Sorusu | Kısa Teknik Yanıt |
|---|---|---|
| 1 | `ConsensusVote` imza doğrulaması gerçekten zorunlu mu? | **Hayır.** `ConsensusVote` imza alanı bile içermiyor; dış sınırda doğrulama yapıldığına dair yorum var ancak o sınır henüz mevcut değil. |
| 2 | `Prepare → PreCommit → Commit` geçişleri doğru uygulanıyor mu? | **Hayır.** Aşama sırası zorunlu değil; `VotePhase::PreCommit` dalı boş yorumdur. |
| 3 | `PreCommit` quorum olmadan `Commit` finalization mümkün mü? | **Evet.** Doğrudan `Commit` oylarıyla (`Prepare` ve `PreCommit` sayısı 0 iken) `finalized_hash` atanabiliyor. |
| 4 | `Locked block` güvenliği round değişimlerinde korunuyor mu? | **Hayır.** Round değişim protokolü ve turlar arası kilit taşıma mekanizması henüz uygulanmamıştır. |
| 5 | Equivocation tespiti ve kanıt kaydı güvenilir mi? | **Hayır.** Aynı faz içi çakışma yakalanıyor fakat kanıt imzasız/doğrulanamaz, sınırsız büyüyebilir ve eski/gelecek turlardaki çakışmalar düşürülüyor. |
| 6 | Validator voting power hesaplamalarında taşma veya tutarsızlık var mı? | **Evet.** `u64` `.sum()` taşabilir, `total.saturating_mul(2)` eşiği bozabilir ve mükerrer doğrulayıcı girişleri toplam güçle lookup arasında tutarsızlık yaratır. |
| 7 | Aynı validator'ın farklı hash'lere oy vermesi engelleniyor mu? | **Kısmen.** Aynı `(height, round, phase)` için engelleniyor; kilit öncesi farklı fazlar arasında ve turlar arası engellenmiyor. |
| 8 | Ağ kesintisi, mesaj tekrarı ve sırasız mesajlar nasıl ele alınıyor? | Yalnızca mevcut `(height, round)` içinde birebir aynı oy idempotent `Ok(())` dönüyor; ağ transportu, timeout, sırasız mesaj tamponu ve rate-limit uygulaması yok. |
| 9 | Node yeniden başladığında konsensüs durumu güvenli biçimde geri yükleniyor mu? | **Hayır.** `InMemoryStorage` ve `ValidatorNode::new_ephemeral()` kullanılıyor; `ConsensusRoundState` ve `SigningWatermark` serileştirilip diske yazılmıyor. |
| 10 | Byzantine validator davranışları için hangi testler eksik? | Bkz. Bölüm 4 (13 maddelik eksik test listesi). |

---

## 3. Ayrıntılı Bulgular

### KYRAX-AUD-001 — `ConsensusVote` Kriptografik İmza Doğrulaması İçermiyor (Kritik — Doğrulanmış Kod Bulgusu)

- **Dosya ve satır:**
  - `crates/kyrax-consensus/src/lib.rs:38-46` (`ConsensusVote`)
  - `crates/kyrax-consensus/src/lib.rs:145-169` (`ConsensusRoundState::record_vote`)
  - `crates/kyrax-network/src/lib.rs:16-33` (`NetworkMessage` — oy mesajı yok)
  - `crates/kyrax-node/src/main.rs:6-23` (doğrulama hattı bağlı değil)
- **Sorunun açıklaması:** `ConsensusVote` yalnızca `{ height, round, phase, block_hash, voter }` alanlarını taşır. Ne `signature`, ne `public_key`, ne de ağ izolasyonu için `chain_id` alanı mevcuttur. `record_vote` yalnızca `model.active_power_of(&vote.voter) == 0` kontrolü yapar; hiçbir imza doğrulaması çağırmaz. `crates/kyrax-consensus/src/lib.rs:38` yorumu doğrulamanın dış sınırda yapılacağını belirtse de projede bu dış sınır uygulanmamıştır (`kyrax-network` ve `kyrax-node` oy alıp doğrulamaz).
- **Güvenlik etkisi:** Gerçek ağa bağlanıldığı anda herhangi bir aktör, aktif bir doğrulayıcının `Address` değerini `voter` alanına yazarak sahte oy üretebilir, sahte finalizasyon tetikleyebilir veya dürüst bir doğrulayıcı aleyhine sahte `EquivocationEvidence` oluşturabilir.
- **Tekrarlanabilir test senaryosu:** `ConsensusRoundState::new(1, 0)` oluşturulur; herhangi bir `KeyPair` veya imza üretmeden `model.validators[0..3]` adresleriyle 3 adet `ConsensusVote` geçildiğinde `record_vote` tamamını `Ok(())` ile kabul eder.
- **Önerilen çözüm:**
  1. İmzalanmamış `VotePayload { chain_id, height, round, phase, block_hash, voter }` ile alan-ayrımlı (`sha256_domain(b"KYRAX_CONSENSUS_VOTE_V1", ...)`) kanonik digest metodu tanımlanmalıdır (mevcut `kyrax-core` `TransactionPayload::signing_digest` desenine uygun olarak).
  2. `SignedConsensusVote { payload, voter_public_key, signature }` yapısı eklenmeli; `record_vote` (veya tip-güvenli `VerifiedConsensusVote` newtype'ı) yalnızca `kyrax-cryptography` Ed25519 doğrulamasından ve `derive_address() == payload.voter` kontrolünden geçmiş oyları kabul etmelidir.
  3. Standart `sha2` / `ed25519-dalek` algoritmaları değiştirilmemelidir.
- **Çözümün diğer modüllere etkisi:** `kyrax-consensus/Cargo.toml` içine `kyrax-cryptography` bağımlılığı gerekir; `crates/kyrax-consensus/src/sim.rs`, `crates/kyrax-consensus/src/lib.rs` testleri ve `crates/kyrax-node/tests/end_to_end.rs` içinde test doğrulayıcıları `KeyPair` ile imzalı oy üretecek şekilde güncellenmelidir.

---

### KYRAX-AUD-002 — `PreCommit` ve `Prepare` Quorum Olmadan `Commit` Finalization Mümkün (Kritik — Doğrulanmış Kod Bulgusu)

- **Dosya ve satır:**
  - `crates/kyrax-consensus/src/lib.rs:171-178` (yalnızca `locked_hash` doluysa çakışma kontrolü)
  - `crates/kyrax-consensus/src/lib.rs:186-203` (`VotePhase::Prepare`, `PreCommit`, `Commit` mantığı)
  - `crates/kyrax-consensus/src/lib.rs:294-347` (mevcut test 0 `PreCommit` oyuyla finalizasyonu doğruluyor)
- **Sorunun açıklaması:** `record_vote` içinde `Commit` oylarının kabul edilmesi veya `finalized_hash` atanması için ne `Prepare` quorum (`locked_hash`) ne de `PreCommit` quorum şartı kontrol edilir. `self.locked_hash` değeri `None` iken bile 3 adet `Commit` oyu (`n=4` için `threshold = 3`) geldiğinde `crates/kyrax-consensus/src/lib.rs:196-201` doğrudan `self.finalized_hash = Some(target_hash)` atar. Üstelik `Prepare` quorum alındıktan sonra bile `PreCommit` aşaması tamamen atlanabilmektedir; mevcut test `locks_on_prepare_quorum_and_finalizes_on_commit_quorum` (satır 294–347) tam olarak 0 `PreCommit` oyuyla geçmektedir.
- **Güvenlik etkisi:** Tek-turlu klasik 3-aşamalı BFT güvenlik ispatı (Prepare → PreCommit/Lock → Commit) devre dışı kalır. Kötü niyetli veya senkronizasyonu bozuk doğrulayıcıların doğrudan `Commit` toplaması durumunda, blok kilitlenmeden/hazırlanmadan finalizasyon gerçekleşebilir ve çatal (fork) riski doğar.
- **Tekrarlanabilir test senaryosu:** `sample_model()` (`n=4`) ile yeni `ConsensusRoundState::new(100, 0)` açılır; hiç `Prepare` ve hiç `PreCommit` oyu vermeden `validators[0..3]` için 3 `VotePhase::Commit` oyu (`block_a`) gönderilir. Sonuçta `locked_hash == None` iken `finalized_hash == Some(block_a)` olur.
- **Önerilen çözüm:** Seçilen nihai konsensüs protokolü şartnamesine (`research/consensus/`) bağlı olarak:
  - `Prepare` quorum oluşmadan `PreCommit` oyları quorum/kilit geçişi üretmemeli (veya kilit kanıtı `PrepareQC` taşımalı),
  - `PreCommit` quorum (`precommitted_hash` / `PreCommitQC`) oluşmadan `Commit` oyları `finalized_hash` üretmemeli,
  - `Commit` finalizasyonunda `self.locked_hash == Some(target_hash)` ve `self.precommitted_hash == Some(target_hash)` açıkça doğrulanmalıdır.
- **Çözümün diğer modüllere etkisi:** `crates/kyrax-consensus/src/lib.rs` içindeki `locks_on_prepare_quorum_and_finalizes_on_commit_quorum` testi `PreCommit` oylarını da içerecek şekilde güncellenmeli; `ConsensusRoundState` yapısına quorum sertifikası (`QuorumCertificate`) veya faz-durum alanları eklenmelidir. `crates/kyrax-consensus/src/sim.rs` ve `end_to_end.rs` davranışı da buna göre doğrulanmalıdır.

---

### KYRAX-AUD-003 — Node Yeniden Başladığında Konsensüs Durumu ve Watermark Kayboluyor (Kritik — Mimari Eksiklik)

- **Dosya ve satır:**
  - `crates/kyrax-node/src/main.rs:13-14` (`InMemoryStorage::default()` ve `ValidatorNode::new_ephemeral()`)
  - `crates/kyrax-validator/src/lib.rs:21-25` (`SigningWatermark` — `Serialize`/`Deserialize` yok)
  - `crates/kyrax-consensus/src/lib.rs:122-129` (`ConsensusRoundState` — `Serialize`/`Deserialize` yok)
  - `crates/kyrax-storage/src/lib.rs:20`, `crates/kyrax-storage/src/lib.rs:43-66` (`StorageNamespace::ValidatorState` hiç kullanılmıyor)
- **Sorunun açıklaması:** Çalışan düğüm ikilisi (`kyrax-node`) yalnızca bellek içi depo (`InMemoryStorage`) ve her açılışta yeniden üretilen geçici anahtar (`ValidatorNode::new_ephemeral()`) kullanmaktadır. Ayrıca `SigningWatermark` ve `ConsensusRoundState` serileştirilemez ve `StorageBackend` içine atomik olarak yazılmaz; `StorageNamespace::ValidatorState` yalnızca enum varyantı olarak tanımlıdır.
- **Güvenlik etkisi:** Kalıcı doğrulayıcı anahtarı entegre edildiğinde bir düğümün oy imzaladıktan sonra çöküp yeniden başlaması hâlinde `SigningWatermark` `(0, 0, None)` değerine ve `locked_hash` `None` değerine döner. Bu durum, dürüst bir doğrulayıcının bile yeniden başlatma sonrası **istemeden çift imza (double-signing / equivocation)** atmasına ve ağır slashing / konsensüs güvenlik ihlaline yol açar.
- **Tekrarlanabilir test senaryosu:** `ValidatorNode` kalıcı olmayan yapıda `(5, 0, block_a)` imzaladıktan sonra süreç yeniden oluşturulduğunda (simüle edilmiş crash/restart), aynı anahtar çifti `(5, 0, block_b)` değerini imzalamaya kalkarsa bellek içi watermark sıfırlandığı için reddedilemez.
- **Önerilen çözüm:**
  1. `SigningWatermark` ve konsensüs durum anlık görüntüsü (en az `height`, `round`, `locked_hash`, `locked_round`, `last_signed_phase`, `PrepareQC`/`PreCommitQC`) için `Serialize`/`Deserialize` eklenmelidir.
  2. `StorageBackend` üzerinden **fsync/WAL destekli kalıcı disk motoru** (ADR ile seçilecek RocksDB/redb) kullanılmalı ve **her imza dışarı gönderilmeden önce** güncellenen watermark diske atomik olarak yazılmalıdır (write-before-sign kuralı).
  3. Bozuk/eksik watermark dosyası tespit edilirse düğüm güvenli şekilde durmalıdır (fail-closed), sıfırdan başlamamalıdır.
- **Çözümün diğer modüllere etkisi:** `kyrax-storage`, `kyrax-validator`, `kyrax-consensus` ve `kyrax-node` arasında yeni bir kalıcılık arayüzü gerekir. `kyrax-node/src/main.rs` geçici anahtar modunu yalnızca açık `--dev-ephemeral` bayrağıyla sınırlandırmalıdır.

---

### KYRAX-AUD-004 — `supermajority_threshold` ve Oy Gücü Toplamalarında `u64` Taşması / Doygunluk Hatası (Kritik — Doğrulanmış Kod Bulgusu)

- **Dosya ve satır:**
  - `crates/kyrax-consensus/src/lib.rs:69-75` (`total_active_power`)
  - `crates/kyrax-consensus/src/lib.rs:79-85` (`supermajority_threshold`, özellikle satır 84: `(total.saturating_mul(2) / 3).saturating_add(1)`)
  - `crates/kyrax-consensus/src/lib.rs:208-214` (`vote_power_for`)
- **Sorunun açıklaması:**
  1. `total_active_power()` ve `vote_power_for()` `.sum()` ile `u64` döndürür; büyük oy güçlerinde debug derlemede panic, release derlemede `2^64` modunda sessiz taşma (wrap-around) üretir.
  2. `supermajority_threshold()` satır 84’te `total.saturating_mul(2)` kullanır. `total > u64::MAX / 2` olduğunda `saturating_mul(2)` değeri `u64::MAX` değerine sabitlenir; ardından `/ 3 + 1` sonucu `6_148_914_691_236_517_206` olur. Bu değer gerçek `floor(2 * total / 3) + 1` değerinden çok küçüktür ve `total == u64::MAX` iken **toplam gücün yalnızca 1/3’üne** düşer.
- **Güvenlik etkisi:** İki ayrı quorum kümesinin en az bir dürüst doğrulayıcıda kesişmesi (`|Q1 ∩ Q2| >= 1`) garantisi tamamen çöker; eşzamanlı iki çelişen blok aynı anda quorum eşiğine ulaşıp güvenlik ihlaline (split finalization) yol açabilir.
- **Tekrarlanabilir test senaryosu:** İki aktif doğrulayıcıya `u64::MAX / 2` ve `u64::MAX / 2` (veya üç doğrulayıcıya `u64::MAX / 3` civarı) güç verilirse:
  - `total_active_power()` gerçek toplamı ya taşırır ya da `u64::MAX`’a yaklaşır,
  - `supermajority_threshold()` gerçek `> 2/3` yerine `u64::MAX / 3 + 1` döndürür.
- **Önerilen çözüm:**
  1. Toplam oy gücü hesaplamalarında `checked_add` kullanarak taşmada açık `ConsensusError::VotingPowerOverflow` döndürülmelidir.
  2. `supermajority_threshold` hesabı `u128` üzerinde `(u128::from(total) * 2) / 3 + 1` şeklinde yapılmalı ve gerekirse sonuç `u128` olarak tutulmalı veya `u64` üst sınırı (ör. `MAX_TOTAL_VOTING_POWER`) genesis/validator-set doğrulamasında zorunlu kılınmalıdır.
  3. Aynı doğrulama `vote_power_for` için de uygulanmalıdır.
- **Çözümün diğer modüllere etkisi:** `ConsensusError` enumuna yeni varyant eklenir; `ConsensusEngine::quorum_threshold` ve `vote_power_for` dönüş tipleri `u64` (kontrollü üst sınırla) veya `u128` olarak güncellenmelidir. `crates/kyrax-node/src/lib.rs` içindeki `GenesisConfig::validate` toplam güç kontrolüyle hizalanmalıdır.

---

### KYRAX-AUD-005 — `Prepare → PreCommit → Commit` Aşama Geçişleri ve `PreCommit` Durumu Eksik (Yüksek — Doğrulanmış Kod Bulgusu)

- **Dosya ve satır:**
  - `crates/kyrax-consensus/src/lib.rs:145-206` (`record_vote`)
  - `crates/kyrax-consensus/src/lib.rs:193-195` (`VotePhase::PreCommit => { // Ready for Commit phase }`)
- **Sorunun açıklaması:** Durum makinesi o an hangi aşamada olduğunu tutmamaktadır. `VotePhase::PreCommit` dalı hiçbir state alanı güncellemez. Ayrıca `Prepare` oyu, `locked_hash` atandıktan sonra bile farklı hash’ler için kabul edilmeye devam etmektedir (farklı validator'lardan geldiğinde `record_vote` satır 172 yalnızca `vote.phase != VotePhase::Prepare` kontrolü yapar).
- **Güvenlik etkisi:** Protokolün aşamalı güvenlik değişmezleri (invariant) ifade edilemez ve `PreCommit` quorum'un gerçekleştiği sonradan kanıtlanamaz.
- **Tekrarlanabilir test senaryosu:** `ConsensusRoundState::new(10, 0)` üzerinde 3 `Prepare(A)` → `locked_hash = Some(A)` ardından dördüncü doğrulayıcı `Prepare(B)` gönderdiğinde hata dönmez; ayrıca `PreCommit` için hiçbir durum alanı gözlemlenemez.
- **Önerilen çözüm:** Açık bir faz/sertifika durum makinesi tanımlanmalı (`Propose → Prepare → PrepareQC/Locked → PreCommit → PreCommitQC → Commit → Finalized`) ve geçersiz/erken faz geçişleri ya açıkça reddedilmeli ya da sınırlı bir bekleyen mesaj tamponunda tutulmalıdır.
- **Çözümün diğer modüllere etkisi:** `ConsensusRoundState` API'si ve `sim.rs` simülasyon döngüsü etkilenir.

---

### KYRAX-AUD-006 — Round Değişimi (`ViewChange`) ve Turlar Arası `locked_hash` Koruması Yok (Yüksek — Mimari Eksiklik)

- **Dosya ve satır:**
  - `crates/kyrax-consensus/src/lib.rs:122-141` (`ConsensusRoundState` tek `(height, round)` için)
  - `crates/kyrax-consensus/src/lib.rs:150-152` (`vote.round != self.round` doğrudan reddediliyor)
  - `crates/kyrax-consensus/src/sim.rs:22-104` (yalnızca tek `round` simüle ediyor)
- **Sorunun açıklaması:** Projede round zaman aşımı, `NewView` / `ViewChange` mesajı, `locked_round` alanı, kilit gerekçesi (`locked_qc` / `prepare_qc`) veya güvenli kilit güncelleme kuralı yoktur. Yeni bir round başlatmak için `ConsensusRoundState::new(height, round + 1)` çağrıldığında `locked_hash` `None` olarak sıfırlanır.
- **Güvenlik etkisi:** Ağda bir liderin çökmesi veya yavaşlaması durumunda sonraki round'a geçilirken önceki round'da `A` bloğuna kilitlenmiş (veya kısmen finalize olmuş) durum kaybolur; round `r+1` üzerinde çelişen `B` bloğunun finalize edilmesi riski doğar.
- **Tekrarlanabilir test senaryosu:** Round `0` üzerinde 3 doğrulayıcı `Prepare(A)` ile `locked_hash = Some(A)` oluşturur; ardından round `1` için `ConsensusRoundState::new(height, 1)` açıldığında `locked_hash == None` olduğu için `B` bloğu engelsiz finalize edilebilir.
- **Önerilen çözüm:** Seçilecek konsensüs ailesine göre (ör. Tendermint/PBFT/HotStuff benzeri) `HeightConsensusState` yapısı kurulmalı; `locked_hash`, `locked_round` ve `valid_hash`/`valid_qc` (veya `high_qc`) alanları round değişimleri boyunca taşınmalı ve yeni round'daki bir teklifin yalnızca geçerli daha yüksek round kilidi/QC kanıtı ile kilit değiştirebilmesi sağlanmalıdır.
- **Çözümün diğer modüllere etkisi:** `kyrax-consensus`, `kyrax-network` (NewView/Timeout mesajları) ve `kyrax-validator` (kalıcı lock/valid state) birlikte güncellenmelidir.

---

### KYRAX-AUD-007 — `ValidatorNode::safe_sign_proposal_digest` Alan Ayrımı ve Bağlam Bilgisi Olmadan İmzalıyor (Yüksek — Doğrulanmış Kod Bulgusu)

- **Dosya ve satır:**
  - `crates/kyrax-validator/src/lib.rs:28-47` (`SigningWatermark::check_and_advance`)
  - `crates/kyrax-validator/src/lib.rs:70-79` (`safe_sign_proposal_digest`)
  - Karşılaştırma: `crates/kyrax-core/src/lib.rs:29-31` (`sha256_domain(b"KYRAX_TX_SIGN_V1", ...)`)
- **Sorunun açıklaması:** `safe_sign_proposal_digest` doğrudan `self.keypair.sign(block_hash.as_bytes())` çağrısı yapar. İmzalanan baytlarda `domain` etiketi, `chain_id`, `height`, `round` veya `VotePhase` yoktur. Aynı zamanda `SigningWatermark` içinde `VotePhase` takibi bulunmaz.
- **Güvenlik etkisi:** Aynı anahtar farklı bağlamlarda (ör. devnet vs testnet, farklı fazlar veya farklı turlar) aynı `block_hash` değerini imzaladığında oluşan imzalar birbirinin yerine yeniden oynatılabilir (cross-chain / cross-phase / cross-round signature replay). İşlem imzalarında alan ayrımı yapılmışken doğrulayıcı imzalarında yapılmamış olması önemli bir güvenlik tutarsızlığıdır.
- **Tekrarlanabilir test senaryosu:** Aynı `ValidatorNode` üzerinden `(5, 0, h1)` ve `(6, 0, h1)` çağrıları yapıldığında her iki çağrı da tamamen özdeş `block_hash` baytlarını imzalayarak **birebir aynı** Ed25519 imzasını üretir.
- **Önerilen çözüm:** İmzalanacak veri `sha256_domain(b"KYRAX_CONSENSUS_MSG_V1", canonical_bytes(chain_id, height, round, phase, block_hash))` biçiminde bağlama özgü kanonik digest olmalıdır. `SigningWatermark` içine `VotePhase` eklenmeli ve aynı `(height, round)` için geri faz geçişi engellenmelidir.
- **Çözümün diğer modüllere etkisi:** `crates/kyrax-validator/Cargo.toml` içine `kyrax-core` veya `kyrax-consensus` bağımlılığı gerekebilir; `ValidatorNode` kurucusuna `chain_id` verilmelidir.

---

### KYRAX-AUD-008 — Equivocation Kanıtı Doğrulanamıyor, Sınırsız Büyüyor ve İlk Çatışmalı Oy Haritada Kalıyor (Yüksek — Doğrulanmış Kod Bulgusu)

- **Dosya ve satır:**
  - `crates/kyrax-consensus/src/lib.rs:49-53` (`EquivocationEvidence`)
  - `crates/kyrax-consensus/src/lib.rs:150-152` (farklı `height`/`round` çakışmalarının erken reddi)
  - `crates/kyrax-consensus/src/lib.rs:159-169` (`self.evidence.push(...)` tekilleştirmesiz ve sınırsız)
  - `crates/kyrax-consensus/src/sim.rs:64-91` (kötü niyetli doğrulayıcının ilk çakışmalı oyu `votes` içinde kalıyor)
- **Sorunun açıklaması:**
  1. `ConsensusVote` imzasız olduğu için `EquivocationEvidence` kriptografik olarak ispatlanabilir değildir (slashing veya ağa yayılım için güvenilmez).
  2. `self.evidence.push(...)` mükerrer `(voter, phase, hash_a, hash_b)` kanıtlarını tekilleştirmez ve üst sınır koymaz. Aynı çelişen oy tekrar tekrar geldiğinde bellek sınırsız büyür.
  3. `vote.height != self.height || vote.round != self.round` kontrolü (satır 150) equivocation tespitinden önce çalıştığı için eski veya gelecek turlarda yakalanan çift oylar kaydedilmeden atılır.
  4. Çift oy tespit edildikten sonra doğrulayıcının **ilk** oyu `self.votes` içinde kalır ve oy gücü sayılmaya devam eder (ör. `sim.rs:64-91`’de Byzantine doğrulayıcı önce `conflicting_block`, sonra `honest_block` gönderdiğinde `conflicting_block` oyu haritada saklanır).
- **Güvenlik etkisi:** Ağda sınırsız bellek tüketimi (DoS), sahte/tekrarlı kanıt spam'i ve çift oy veren doğrulayıcının o turun oy sayımında hâlâ etkili kalması (oy kirletme) riski oluşur.
- **Tekrarlanabilir test senaryosu:** Tek bir `voter` için önce `Prepare(h1)`, ardından 10.000 kez `Prepare(h2)` çağrıldığında `round.evidence.len() == 10_000` olur; ayrıca `votes` içinde `h1` oyu geçerli olarak sayılmaya devam eder.
- **Önerilen çözüm:**
  1. `EquivocationEvidence` her iki imzalı oyu ve `chain_id` değerini taşımalı ve `verify(&self)` metoduna sahip olmalıdır.
  2. Kanıtlar `(height, round, phase, voter)` anahtarlı bir `BTreeMap` veya sınırlı bir set içinde tekilleştirilmelidir.
  3. Doğrulanmış equivocation sonrası ilgili doğrulayıcının oyunun sayımdan düşürülüp düşürülmeyeceği (veya kanıt bazlı slashing/jailing süreci) protokol spesifikasyonunda açıkça tanımlanmalıdır.
- **Çözümün diğer modüllere etkisi:** `ConsensusRoundState::evidence` alanı `Vec` yerine tekilleştirilmiş/sınırlı koleksiyon olduğunda `sim.rs` ve `end_to_end.rs` üzerindeki `.len()` kontrolleri uyumlu tutulabilir veya yardımcı metot sağlanabilir.

---

### KYRAX-AUD-009 — `QuorumModel` İçinde Mükerrer Doğrulayıcı Adresleri Tutarsızlığa Yol Açıyor (Orta — Doğrulanmış Kod Bulgusu)

- **Dosya ve satır:**
  - `crates/kyrax-consensus/src/lib.rs:64-75` (`QuorumModel` ve `total_active_power`)
  - `crates/kyrax-consensus/src/lib.rs:103-109` (`active_power_of`)
  - Karşılaştırma: `crates/kyrax-node/src/lib.rs:73-93` (`GenesisConfig::validate` tekillik kontrolü yapıyor)
- **Sorunun açıklaması:** `QuorumModel::validators` açık bir `Vec<ValidatorInfo>` alanıdır ve `total_active_power()` tüm aktif kayıtları toplarken `active_power_of()` yalnızca `.find(...)` ile **ilk** eşleşen kaydın gücünü döndürür. `QuorumModel` üzerinde doğrulayıcı tekilliği veya sıfır-olmayan güç doğrulayan bir kurucu yoktur.
- **Güvenlik etkisi:** Aynı adresin yanlışlıkla veya kötü niyetli güncelleme sonucu listede iki kez bulunması durumunda `total_active_power` şişer (quorum ulaşılamaz hâle gelir = liveness kaybı) ve `active_power_of` farklı bir değer döndürerek oy gücü hesabında tutarsızlık yaratır.
- **Tekrarlanabilir test senaryosu:** `QuorumModel` içinde aynı `addr` için `[power=10, power=10]` ve diğer iki validator için `[power=10, power=10]` verilirse `total_active_power() == 40`, `threshold == 27` olur; ancak `addr` oy verdiğinde `active_power_of(&addr)` yalnızca `10` döndürür, tüm benzersiz aktif doğrulayıcılar oy verse dahi toplam `30` (veya ilk kaydı düşükse `< 27`) olarak hesaplanır.
- **Önerilen çözüm:** `QuorumModel::new(validators)` doğrulayıcı kurucusu eklenmeli; `validators` alanı özel (`private`) yapılarak mükerrer adres, sıfır/geçersiz oy gücü ve `u64` toplam taşması kurulum anında reddedilmelidir. İçeride `BTreeMap<Address, ValidatorInfo>` kullanılması tutarsızlığı yapısal olarak ortadan kaldırır.
- **Çözümün diğer modüllere etkisi:** `sim.rs`, `kyrax-consensus` testleri ve `end_to_end.rs` içinde struct literal yerine `QuorumModel::new(...)` kullanılacaktır.

---

### KYRAX-AUD-010 — Kilitlenme Öncesinde Aynı `(height, round)` İçinde Farklı Fazlarda Farklı Hash’lere Oy Verilebiliyor (Orta — Doğrulanmış Kod Bulgusu)

- **Dosya ve satır:**
  - `crates/kyrax-consensus/src/lib.rs:159-160` (`key = (vote.phase, vote.voter)`)
  - `crates/kyrax-consensus/src/lib.rs:171-178` (yalnızca `locked_hash` doluysa çakışma reddediliyor)
- **Sorunun açıklaması:** Bir doğrulayıcı henüz `Prepare` quorum (`locked_hash`) oluşmadan önce aynı `(height, round)` içinde `Prepare(block_a)`, `PreCommit(block_b)` ve `Commit(block_c)` oylarını gönderebilir. `record_vote` üçünü de `Ok(())` ile kabul eder ve hiçbir uyarı veya `EquivocationEvidence` üretmez.
- **Güvenlik etkisi:** Her ne kadar bu durum tek başına `BFT` kuralının tümünü tek başına kırmasa da (`KYRAX-AUD-002` ile birleştiğinde çok kritikleşir), protokolün tutarlı faz-içi bağlayıcılık kuralını gevşetir ve anormal doğrulayıcı davranışlarının gözden kaçmasına yol açar.
- **Tekrarlanabilir test senaryosu:** `ConsensusRoundState::new(7, 0)` içinde `validators[0]` sırasıyla `Prepare(block_a)`, `PreCommit(block_b)` ve `Commit(block_c)` gönderir; üçü de `Ok(())` döner ve `evidence` boş kalır.
- **Önerilen çözüm:** Kilit/QC mekanizması eklendiğinde (`KYRAX-AUD-002`, `KYRAX-AUD-005`), bir doğrulayıcının `PreCommit` veya `Commit` oyunun geçerli sayılması için önceki aşamanın `QC` kanıtı ile aynı hash'i (veya geçerli `locked_hash` değerini) taşıması zorunlu kılınmalıdır.
- **Çözümün diğer modüllere etkisi:** `ConsensusRoundState` ve oy doğrulama kuralları `KYRAX-AUD-002` çözümüyle birlikte güncellenir.

---

### KYRAX-AUD-011 — Ağ Kesintisi, Mesaj Tekrarı, Rate-Limit ve Sırasız Mesaj Yönetimi Henüz Uygulanmamış (Düşük / Mimari Eksiklik)

- **Dosya ve satır:**
  - `crates/kyrax-network/src/lib.rs:16-33` (`NetworkMessage` konsensüs mesajı içermiyor)
  - `crates/kyrax-network/src/lib.rs:37-62` (`RateLimitPolicy` içinde `max_messages_per_sec` ve `max_inbound_peers` uygulanmıyor)
  - `crates/kyrax-consensus/src/lib.rs:98` (`(height.saturating_add(round) as usize) % active.len()`)
  - `crates/kyrax-consensus/src/lib.rs:150-152`, `crates/kyrax-consensus/src/lib.rs:168`
- **Sorunun açıklaması:**
  - **Tekrarlı mesaj (aynı round):** `record_vote` satır 168 birebir aynı oyu `Ok(())` döndürerek idempotent biçimde yok sayar; bu doğru bir davranıştır.
  - **Sırasız mesaj:** Mevcut `(height, round)` dışındaki tüm oylar anında `WrongHeightOrRound` ile düşürülür; sınırlı bir gelecek-round/gelecek-height tamponu yoktur.
  - **Ağ kesintisi ve rate-limit:** Gerçek TCP/QUIC transportu, peer keşfi, `max_messages_per_sec` token-bucket sınırlayıcısı, `max_inbound_peers` sınırı ve blok/QC senkronizasyon mantığı henüz yazılmamıştır.
  - **Düşük gözlem (satır 98):** `height.saturating_add(round)` çok uç değerlerde (`u64::MAX`) sabit indekse takılır ve 32-bit hedeflerde `as usize` kırpma yapar (`u128` aritmetiği daha temizdir).
- **Güvenlik etkisi:** Gerçek ağda kısa süreli gecikme veya paket sırasızlığı canlılık (liveness) kaybına ve gereksiz tur zaman aşımlarına yol açabilir; uygulanmamış rate-limit politikası ise DoS koruması sağlamaz.
- **Tekrarlanabilir test senaryosu:** `ConsensusRoundState::new(10, 0)` durumuna `round = 1` için erken gelen geçerli bir oy gönderildiğinde kalıcı olarak düşürülür (`Err(WrongHeightOrRound)`).
- **Önerilen çözüm:** P2P katmanı eklendiğinde imzalı `ConsensusVote`/`Proposal`/`Timeout`/`QuorumCertificate` mesajları `NetworkMessage` içine alınmalı, `validate_frame_size` ve per-peer token-bucket rate-limit serileştirmeden **önce** uygulanmalı, ayrıca gelecek `(height, round)` mesajları için bellek-sınırlı bir önbellek tasarlanmalıdır.
- **Çözümün diğer modüllere etkisi:** `kyrax-network`, `kyrax-consensus` ve `kyrax-node` arasında olay döngüsü (async runtime / `tokio`) entegrasyonu gerektirir.

---

### KYRAX-AUD-012 — `GenesisConfig::validate` Adres Biçimi/Toplam Güç ve `serde_sig` Bellek Gözlemi (Bilgilendirici Gözlem)

- **Dosya ve satır:**
  - `crates/kyrax-node/src/lib.rs:43-96` (`GenesisValidator` ve `GenesisConfig::validate`)
  - `crates/kyrax-node/src/lib.rs:118` ve `crates/kyrax-node/tests/end_to_end.rs:29` (`kyx1_{i:040x}` — 20 baytlık test adresi; `kyrax-types/src/lib.rs:14` ise `ADDRESS_LEN = 32` bayt / 64 hex karakter)
  - `crates/kyrax-cryptography/src/lib.rs:73-86` (`serde_sig::deserialize`)
- **Sorunun açıklaması:**
  1. `GenesisConfig::validate` validator adreslerinin geçerli `kyx1_` + 64 hex karakter (32 bayt) biçiminde olup olmadığını ve toplam `voting_power` değerinin taşmadığını kontrol etmez; ayrıca `crates/kyrax-node/src/main.rs` henüz bir genesis dosyası yükleyip doğrulamaz.
  2. `serde_sig::deserialize` gelen veriyi önce `Vec<u8>` olarak ayırıp sonra 64 baytlık diziye dönüştürür. Dış ağ katmanında `validate_frame_size` (2 MiB) deserializasyondan önce çalışmadıkça büyük bir dizi bellek tahsisine neden olabilir.
  3. `kyrax-cryptography` içindeki `sha2` (`Sha256`), `ed25519-dalek` ve `OsRng` kullanımı ile `KeyPair`'in `Debug` çıktısında gizli anahtarın `[REDACTED]` olarak maskelenmesi doğru uygulanmıştır.
- **Güvenlik etkisi:** Doğrudan konsensüs güvenliği açığı değildir; ancak genesis parse/validasyon tutarsızlığı ve untrusted ağ girdisinde gereksiz bellek tüketimi riski oluşturur.
- **Tekrarlanabilir test senaryosu:** `GenesisConfig` içine `"address": "gecersiz"` ve 4 adet `voting_power: u64::MAX` girildiğinde `validate()` şu an `Ok(())` döner.
- **Önerilen çözüm:** `GenesisConfig::validate` içine sıkı `Address` ayrıştırma ve `checked_add` toplam güç kontrolü eklenmeli; `serde_sig` için `serde::de::Visitor` (`visit_bytes`) ile sabit 64 bayt okuma tercih edilmelidir (kriptografik algoritma değişmez).
- **Çözümün diğer modüllere etkisi:** `kyrax-node/src/lib.rs` ve `tests/end_to_end.rs` içindeki 40-hex test adresleri 64-hex (`{i:064x}`) biçimine güncellenmelidir.

---

## 4. Eksik Byzantine ve Güvenlik Test Senaryoları

Mevcut test paketi (`cargo test --workspace --all-features`: 28/28 geçti) yalnızca temel pozitif akışları ve tek turluk kısıtlı hata durumlarını kapsar. Aşağıdaki testler **henüz mevcut değildir**:

1. **Sahte / eksik / yanlış anahtarlı oy imzası reddi** (`KYRAX-AUD-001`).
2. **Farklı `chain_id` ve farklı `VotePhase` imza replay reddi** (`KYRAX-AUD-001`, `KYRAX-AUD-007`).
3. **`Prepare` ve `PreCommit` olmadan doğrudan `Commit` quorum saldırısı** (`KYRAX-AUD-002`).
4. **`Prepare` quorum sonrası `PreCommit` atlanarak `Commit` gönderilmesi reddi** (`KYRAX-AUD-002`, `KYRAX-AUD-005`).
5. **Kilit öncesi aynı `(height, round)` içinde farklı fazlarda farklı hash oylama testi** (`KYRAX-AUD-010`).
6. **Çok turlu (multi-round / view-change) kilit koruma testi:** Round `r`'de `A` üzerine kilitlendikten sonra round `r+1`'de kötü niyetli liderin `B` önerisiyle çatal oluşturulamaması (`KYRAX-AUD-006`).
7. **`f >= n/3` sınırı ve asimetrik ağırlıklı (weighted) Byzantine güç bölünmesi testleri** (ör. `n=4, f=2`, `n=7, f=2`, yüksek ağırlıklı tek doğrulayıcı).
8. **Büyük `voting_power` değerleriyle `u64` taşma ve `supermajority_threshold` doğruluk testleri** (`u64::MAX / 2 + 1`, `u64::MAX`) (`KYRAX-AUD-004`).
9. **Mükerrer doğrulayıcı adresi ve sıfır/pasif doğrulayıcı mutasyon testleri** (`KYRAX-AUD-009`).
10. **Equivocation kanıt spam / DoS testi ve ilk-gelen çakışmalı oyun haritada kalıp kalmadığı testi** (`KYRAX-AUD-008`).
11. **Ağ bölünmesi (partition), mesaj gecikmesi, sıra dışı teslimat ve bölüm iyileşmesi (heal) simülasyonu** (`KYRAX-AUD-011`).
12. **Crash & restart sonrası çift imza engelleme testi:** İmza sonrası süreç sonlanması ve kalıcı watermark/lock ile güvenli geri yükleme (`KYRAX-AUD-003`).
13. **Serileştirme ve durum makinesi fuzz/property testleri** (`cargo-fuzz` / `proptest` — ör. `bincode` girdileri, rastgele oy dizilerinde "asla iki farklı `finalized_hash` üretilmez" değişmezi).

---

## 5. Önerilen Düzeltme Sırası (Kod Değişikliği Aşamasına Geçildiğinde)

1. **Faz A (Tip & Kriptografik Sınır):** `KYRAX-AUD-004`, `KYRAX-AUD-009`, `KYRAX-AUD-007` ve `KYRAX-AUD-001` (imzalı, alan-ayrımlı, `chain_id` bağlı oylar ve taşmasız `QuorumModel`).
2. **Faz B (Durum Makinesi Güvenliği):** `KYRAX-AUD-002`, `KYRAX-AUD-005`, `KYRAX-AUD-010` ve `KYRAX-AUD-008` (sıkı `Prepare → PreCommit/QC → Commit` geçişleri ve doğrulanabilir/tekilleştirilmiş kanıt kaydı).
3. **Faz C (Turlar Arası & Kalıcılık Güvenliği):** `KYRAX-AUD-006` ve `KYRAX-AUD-003` (`ViewChange`/`locked_round`/`QC` taşıma ve write-before-sign kalıcı `SigningWatermark`).
4. **Faz D (Ağ & Dayanıklılık Testleri):** `KYRAX-AUD-011`, `KYRAX-AUD-012` ve Bölüm 4'teki 13 Byzantine/partition/restart/fuzz testi.

---

## 6. Sınırlamalar ve Dürüstlük Beyanı

- Bu rapor yalnızca mevcut çalışma alanındaki Rust kaynak kodunun statik incelenmesine dayanmaktadır.
- Bu denetim turunda **hiçbir kaynak kod veya test değiştirilmemiştir**.
- Yeni bir GitHub Actions çalıştırması veya dış ağ/canlı blockchain testi yapılmamıştır.
- Konsensüs protokolü **`RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`** durumundadır; bu denetim bir güvenlik sertifikası veya Mainnet onayı değildir.
