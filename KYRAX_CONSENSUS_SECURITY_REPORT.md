# KYRAX — Konsensüs Güvenlik ve BFT Senaryo Raporu

**Durum:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`  
**Genel Sonuç:** `KISMEN DOĞRULANDI` (63/63 workspace + 10 BFT güvenlik senaryosu doğrulandı; ancak resmi/biçimsel ispat, sürekli `cargo-fuzz`, harici HSM sürücüsü ve harici güvenlik denetimi açık.)  
**Kısıtlar:** Kriptografik standartlar (`sha2`, `ed25519-dalek`) değiştirilmedi, güvenlik kontrolleri gevşetilmedi, sahte çıktı üretilmedi.

---

## Yapılan işlem

1. **Konsensüs Mesajı Domain Ayrımı Doğrulaması (`crates/kyrax-consensus/src/lib.rs`):**
   - `ConsensusVote` (`KYRAX_CONSENSUS_VOTE_V1`), `BlockProposal` (`KYRAX_BLOCK_PROPOSAL_V1`), `ViewChangeMessage` (`KYRAX_VIEW_CHANGE_V1`) ve `NewViewMessage` (`KYRAX_NEW_VIEW_V1`) yapılarının aynı zincir/yükseklik/tur/hash bağlamında 4 benzersiz SHA-256 digest ürettiğini doğrulayan `domain_separation_isolates_all_consensus_message_digests` birim testi eklendi.
2. **Gelecek Tamponda Erken Equivocation Reddi (`crates/kyrax-network/src/lib.rs`):**
   - `FutureMessageBuffer::push` içine `NetworkError::EquivocationDetected` kontrolü eklenerek aynı `(height, round, phase, voter)` için çelişen blok hash'li ikinci bir oyun daha tamponlanmadan reddedilmesi sağlandı.
3. **10 Otomatik Güvenlik ve Hata Senaryosunun Doğrulanması (`four_process_p2p`, `consensus_scenarios`, `four_node_devnet`, `restart_safety`, `kyrax-consensus`):**
   - **Senaryo 1 (Normal 4 node blok üretimi):** `four_process_p2p` (4 gerçek OS süreci, `Commit` QC + tüm bireysel Ed25519 imzalar ve 4 node'da özdeş blok hash'i).
   - **Senaryo 2 (1 validator kapatma -> 3/4 quorum devamı):** `four_process_p2p` (`val-4` kill -> `peers=2`, `height=3` finalizasyon).
   - **Senaryo 3 (Validator yeniden başlatma ve blok eşitleme):** `four_process_p2p` (`val-4` yeniden başlatma -> `308 ms` release / `448 ms` debug içinde bağlanma, `height=3` özdeş hash sync, `height=4` ortak finalizasyon).
   - **Senaryo 4 (2 validator bağlantısı kesilmesi -> güvenli durma -> 3. dönünce devam):** `consensus_scenarios` (`node-3` ve `node-4` kill -> `2/4 = 200 < 267` ile 1.8s boyunca 0 çatal ve finalizasyon durması; `node-3` geri dönünce `300 >= 267` ile liveness devamı).
   - **Senaryo 5 (Aynı validator'ın 2 bloğa oy vermesi / Equivocation):** `consensus_scenarios` (canlı Noise XX TCP üzerinden `node-4` anahtarıyla iki çelişen `Prepare` oyu -> `rejected_invalid_messages` `0 -> 1` artışı) + `detects_verifiable_equivocation_deduplicates_and_excludes_from_tally`.
   - **Senaryo 6 (Yanlış `chain_id` mesajlarının reddedilmesi):** `four_process_p2p` (`kyrax-attacker-chain-99` Noise XX el sıkışma reddi) + `rejects_forged_signature_wrong_chain_id_and_voter_mismatch`.
   - **Senaryo 7 (Eski yükseklik/tur blok ve oy reddi):** `four_process_p2p` (`height=1` `ConsensusVote` reddi) + `consensus_scenarios` (`height=0` `BlockProposal` reddi).
   - **Senaryo 8 (Geçersiz imzalı mesajların reddi):** `four_process_p2p` (sahte Ed25519 imzalı `ConsensusVote` -> `rejected_invalid_messages` artışı) + `future_buffer_verifies_before_insert_bounds_capacity_and_drains_ready`.
   - **Senaryo 9 (Tekrarlanan / replay mesajların sistemi bozmaması):** `four_process_p2p` (aynı `Ping(7777)` karesi tekrar gönderildiğinde `ReplayCache` tetiklenip `rejected_stale_messages` artışı) + `noise_tcp_mutual_auth_vote_exchange_replay_and_buffer_guard`.
   - **Senaryo 10 (Restart sonrası watermark ve konsensüs güvenliğinin korunması):** `four_process_p2p` (`val-4` `watermark.last_height >= 2` korunumu) + `restart_safety` + `persistent_file_key_and_watermark_survive_restart_and_block_double_sign`.
4. **Ek BFT Garantileri:**
   - `u128` aritmetiği ile `voting_power` taşma koruması (`supermajority_threshold_handles_large_u64_power_without_overflow`),
   - Sıkı `Prepare -> PreCommit -> Commit` geçiş sırası (`rejects_premature_precommit_and_commit_without_prior_quorums`),
   - Çok turlu kilit taşıma kuralları (`multi_round_view_change_preserves_locked_block_and_blocks_fork`, `multi_round_partition_heal_prevents_stale_round_fork_and_finalizes`).

---

## İncelenen dosyalar

- `crates/kyrax-consensus/src/lib.rs`
- `crates/kyrax-consensus/src/view_change.rs`
- `crates/kyrax-consensus/src/sim.rs`
- `crates/kyrax-validator/src/lib.rs`
- `crates/kyrax-validator/src/key_manager.rs`
- `crates/kyrax-network/src/lib.rs`
- `crates/kyrax-node/src/daemon.rs`
- `crates/kyrax-node/tests/consensus_scenarios.rs`
- `crates/kyrax-node/tests/four_process_p2p.rs`
- `crates/kyrax-node/tests/restart_safety.rs`

---

## Gerçekten çalıştırılan komutlar

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features -q
cargo test --release -p kyrax-node --test consensus_scenarios -- --nocapture
cargo fuzz --version 2>&1 || echo CARGO_FUZZ_NOT_INSTALLED
```

---

## Test sonuçları

- **`cargo clippy --workspace --all-targets --all-features -- -D warnings`:** Geçti (0 kod uyarısı; çıkış `0`).
- **`cargo test --workspace --all-features -q`:** **63 / 63 geçti, 0 başarısız, 0 yoksayılan** (`kyrax-consensus`: 20, `kyrax-core`: 2, `kyrax-cryptography`: 4, `kyrax-execution`: 4, `kyrax-ledger`: 3, `kyrax-network`: 6, `kyrax-node`: 4 birim + 8 entegrasyon, `kyrax-storage`: 3, `kyrax-types`: 3, `kyrax-validator`: 6).
- **`cargo test --release -p kyrax-node --test consensus_scenarios -- --nocapture`:**
  - `two_validator_disconnect_halts_safely_and_byzantine_equivocation_rejected_over_p2p`: **GEÇTİ**
    - `Scenario 5 & 7 rejection on node-1: invalid 0 -> 1, stale 6 -> 7`
    - `Scenario 4 verified: halted safely at height=2 with 2/4 online, resumed to height=3 when 3rd joined`
  - `measure_ed25519_transaction_and_vote_verification_latency`: **GEÇTİ** (`53.35 µs/tx`, `55.15 µs/vote`).

---

## Başarısız testler

- Son çalıştırmada başarısız test **yoktur** (`0 failed`).

---

## Eksik bağımlılıklar

- **`cargo-fuzz` + Rust nightly + LLVM libFuzzer:** Ortamda kurulu değildir (`CARGO_FUZZ_NOT_INSTALLED`); `fuzz/` hedefleri (`fuzz_block_header`, `fuzz_consensus_vote`, `fuzz_network_frame`, `fuzz_transaction`) canlı fuzzing koşumuna sokulamamıştır.
- **TLA+ / Coq / Apalache gibi biçimsel doğrulama aracı:** Çok turlu BFT güvenliği/canlılığı için mekanik ispat yapılmamıştır.

---

## Güvenlik riskleri

1. **HSM/KMS Somut Sürücüsü Açık:** `ProductionValidator` modu `HsmProvider` olmadan fail-closed reddedilir (doğru davranış), ancak gerçek PKCS#11 / bulut KMS uygulaması henüz yazılmamıştır.
2. **Eşzamanlı Blok Payload Doğrulaması:** Şu an konsensüs oylaması deterministik aday blok hash'leri üzerinden test edilmiştir; tam işlem yürütme + `state_root` + blok boyutu doğrulaması konsensüs döngüsüne bağlanmalıdır.
3. **Slashing / Jail Otomasyonu:** `EquivocationEvidence` üretilip kriptografik olarak doğrulanmaktadır ancak zincir üstü otomatik stake kesme (slashing) ve validator setinden düşürme yürütücüye henüz bağlanmamıştır.
4. **Durum:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`.

---

## Sonraki geliştirme adımları

1. Nightly araç zinciriyle `fuzz/` altındaki 4 hedefi sürekli CI fuzzing'e (`cargo +nightly fuzz run`) almak.
2. `EquivocationEvidence` kanıtlarını blok içi özel sistem işlemine bağlayıp doğrulayıcı jailing/slashing kuralını uygulamak.
3. `ProductionValidator` için PKCS#11 / AWS KMS / HashiCorp Vault `HsmProvider` sürücüsünü geliştirmek.
4. Bağımsız üçüncü taraf kriptografi ve konsensüs güvenlik denetimi yaptırmak.
