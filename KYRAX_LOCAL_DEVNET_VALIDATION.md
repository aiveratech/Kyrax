# KYRAX — Yerel Devnet Doğrulama Raporu

**Depo:** `https://github.com/aiveratech/Kyrax`  
**Durum:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`  
**Tarih:** 2026-12-24  
**Kriptografik Algoritmalar:** Değiştirilmedi (`sha2`, `ed25519-dalek`, `OsRng`, `snow 0.9` — `Noise_XX_25519_ChaChaPoly_SHA256`). Özel kripto üretilmedi.  
**Yayın / Canlı Ağ / Mainnet:** Yapılmadı (`Publish`, `Deploy`, `Mainnet` ve halka açık testnet başlatılmadı).

---

## 1. Tekrarlanabilir Ortam ve Yapılandırma Özeti

- **`.env.example`:** Tüm portal ve node ortam değişkenleri (`PORT`, `KYRAX_NETWORK`, `KYRAX_NETWORK_MODE`, `KYRAX_CHAIN_ID`, `KYRAX_RPC_BIND`, `KYRAX_P2P_BIND`, `KYRAX_LOG_LEVEL`, `KYRAX_VALIDATOR_MODE`, `KYRAX_DATA_DIR`, `KYRAX_KEY_FILE`, `KYRAX_BOOTSTRAP_PEERS`, `KYRAX_METRICS_BIND`) biçimleri, güvenli yerel varsayılanları ve zorunluluk durumlarıyla belgelendi; gerçek gizli anahtar, seed veya kişisel token istenmez.
- **`docker-compose.yaml` & `Dockerfile`:** 4 bağımsız doğrulayıcı (`kyrax-validator-1..4`), ayrı kalıcı hacimler (`val-1-data..val-4-data`), ayrı keystore (`KYRAX_KEY_FILE=/data/validator.key`), ayrı watermark (`AtomicFileStorage` `/data/node_state.stg`), ayrı portlar (`26656/26657/9101`..`26686/26687/9104`) ve `kyrax-portal` ile yapılandırıldı.
- **`scripts/verify-workspace.sh` & `devnet/local-devnet.md`:** Tek komutla Rust biçim, Clippy, tüm testler, release derleme, web lint/build ve araç erişim kontrolü çalışacak şekilde düzenlendi.

---

## 2. Ortam Değişkenleri Denetimi (`crates/kyrax-node`)

| Değişken | Kullanıldığı Dosya / Fonksiyon | Beklenen Biçim | Güvenli Varsayılan | Zorunlu mu? |
|---|---|---|---|---|
| `KYRAX_NETWORK` | `crates/kyrax-node/src/main.rs` (`main`), `src/lib.rs` (`NodeConfig::apply_env_overrides`) | `local-devnet` \| `simulated-devnet` (`mainnet`/`live`/`public-testnet` fail-closed reddedilir) | `local-devnet` | Hayır |
| `KYRAX_CHAIN_ID` | `crates/kyrax-node/src/main.rs`, `src/lib.rs`, `server.ts` (`/api/v1/network`) | Boş olmayan `ChainId` dizgisi | `kyrax-local-devnet-0` | Hayır |
| `KYRAX_RPC_BIND` | `crates/kyrax-node/src/main.rs`, `src/lib.rs` (`SocketAddr` ayrıştırma) | Geçerli `ip:port` | `127.0.0.1:26657` | Hayır |
| `KYRAX_P2P_BIND` | `crates/kyrax-node/src/main.rs`, `src/lib.rs` (`SocketAddr` ayrıştırma) | Geçerli `ip:port` | `127.0.0.1:26656` | Hayır |
| `KYRAX_LOG_LEVEL` | `crates/kyrax-node/src/main.rs` (`parse_tracing_level`), `src/lib.rs` | `trace` \| `debug` \| `info` \| `warn` \| `error` | `info` | Hayır |
| `KYRAX_BOOTSTRAP_PEERS` | `crates/kyrax-node/src/main.rs`, `src/lib.rs` | Virgülle ayrılmış `host:port` listesi | *(boş)* | Hayır |

---

## 3. Gerçek 4-Node TCP ve Konsensüs Sonuçları (`crates/kyrax-node/tests/four_node_devnet.rs`)

Çalıştırılan komut: `cargo test -p kyrax-node --test four_node_devnet -- --nocapture`  
Gerçek sonuç: **`test result: ok. 1 passed; 0 failed; 0 ignored; finished in 12.92s`**

Her node ayrı `data_dir/val-{1..4}`, ayrı `0o600` `FileKeyManager` (`validator.key`), ayrı `AtomicFileStorage` + `SigningWatermark` (`node_state.stg`), ayrı Curve25519 Noise XX `PeerId` ve ayrı `127.0.0.1:0` P2P/RPC portlarıyla çalıştı:

| # | Senaryo | Doğrulama Sonucu |
|---|---|---|
| 1 | 4 node'un gerçek Noise XX TCP üzerinden blok anlaşması | `Prepare -> PreCommit -> Commit` ile `height=1`'de 4/4 düğüm aynı `finalized_hash` değerine ulaştı — **GEÇTİ** |
| 2 | Node kapanması ve yeniden katılma (`val-4`) | Restart sonrası aynı validator adresi, aynı `PeerId` ve `SigningWatermark(1, 0, Commit)` geri yüklendi — **GEÇTİ** |
| 3 | Tek node bağlantı kesintisi (`val-4` çevrimdışı) | Kalan 3/4 node (`power=3 >= 3`) `height=2`'yi finalize etti; ardından `Commit` QC gerçek TCP ile `val-4`'e aktarıldı — **GEÇTİ** |
| 4 | 2 vs 2 ağ bölünmesi (partition) | İki grup da (`block_3a` vs `block_3b`) `locked_hash == None`, `finalized_hash == None` (çatal oluşmadı) — **GEÇTİ** |
| 5 | Ağ birleşmesi ve güvenli toparlanma | `SignedNewView` doğrulaması ve `round 1` oylaması ile iki grup tek kanonik `block_3a` üzerinde finalize oldu — **GEÇTİ** |
| 6 | Çift imza / equivocation engeli | Restart sonrası çelişkili imza `DoubleSignPrevented` verdi; ağdaki çakışmalı oy `EquivocationEvidence` üretti ve sayımdan dışlandı — **GEÇTİ** |
| 7 | Eski tur mesajı ve eski QC reddi | `FutureMessageBuffer::push` `StaleMessage`, `advance_round` `StaleQuorumCertificate` döndürdü — **GEÇTİ** |
| 8 | Hatalı/imzasız/yanlış `chain_id` mesaj reddi | Sıfır/aşırı çerçeve başlığı, kesik `bincode`, bozuk imza, yetkisiz validator ve yanlış `chain_id` Noise handshake reddedildi — **GEÇTİ** |

**Başarısız senaryo:** Bu ortamda çalıştırılan testlerde **0 başarısız senaryo** vardır.

---

## 4. Docker Compose & `cargo-fuzz` Hazırlığı (Çalıştırılamayanlar ve Beklenen Çıktılar)

Bu ortamda `docker` ve `cargo-fuzz` kurulu **değildir** (`verify-workspace.sh` çıktısı: `INFO: Docker / Docker Compose v2 not installed`, `INFO: cargo-fuzz not installed`); bu nedenle konteynerler ve libFuzzer **çalıştırılmamıştır**.

### Docker Compose Çalıştırma Komutları & Beklenen Çıktı (Docker Kurulu Ortamda)
```bash
docker compose --profile devnet up --build -d
docker compose --profile devnet ps
curl -s http://127.0.0.1:9101/metrics | grep -E "kyrax_is_live_network|kyrax_consensus_info"
# Beklenen çıktı:
# kyrax-val-1..4 ve kyrax-developer-portal -> Up
# kyrax_is_live_network 0
# kyrax_consensus_info{status="RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE"} 1

# Kapatma / yeniden başlatma ve ağ bölünmesi:
docker compose --profile devnet stop kyrax-validator-4 && docker compose --profile devnet start kyrax-validator-4
docker network disconnect kyrax-devnet kyrax-val-3 && docker network disconnect kyrax-devnet kyrax-val-4
docker network connect kyrax-devnet kyrax-val-3 && docker network connect kyrax-devnet kyrax-val-4
```

### `cargo-fuzz` Hedefleri & Çalıştırma Komutları (Nightly + `cargo-fuzz` Kurulu Ortamda)
Hazır hedefler (`fuzz/Cargo.toml`): `fuzz_signature`, `fuzz_vote_deserialize`, `fuzz_qc_verify`, `fuzz_frame_header`.
```bash
rustup toolchain install nightly && cargo install cargo-fuzz
cd fuzz
cargo +nightly fuzz run fuzz_signature -- -max_total_time=60
cargo +nightly fuzz run fuzz_vote_deserialize -- -max_total_time=60
cargo +nightly fuzz run fuzz_qc_verify -- -max_total_time=60
cargo +nightly fuzz run fuzz_frame_header -- -max_total_time=60
```

---

## 5. Bu Turda Gerçekten Çalıştırılan Doğrulamalar

| Komut | Sonuç | Özet Çıktı |
|---|---|---|
| `bash -n scripts/verify-workspace.sh && bash -n scripts/start-devnet.sh` | **GEÇTİ** | `SH_SYNTAX_OK` |
| `node -e "JSON.parse(...genesis.example.json)"` | **GEÇTİ** | `GENESIS_JSON_OK` |
| `./scripts/verify-workspace.sh` | **GEÇTİ** | `VERIFY_SCRIPT_EXIT=0` (Rust fmt, Clippy `-D warnings`, workspace tests, release build, `npm run lint`, `npm run build`) |
| `cargo test --workspace --all-features` | **GEÇTİ** | **59 passed; 0 failed; 0 ignored** (19+2+4+4+3+6+4+1+1+3+3+3+6) |
| `cargo test -p kyrax-node --test four_node_devnet -- --nocapture` | **GEÇTİ** | `1 passed; 0 failed` (`12.92s`) |
| `npm run lint` (`tsc --noEmit`) & `npm run build` (`vite build`) | **GEÇTİ** | `✓ built in 541ms`, `dist/index.html` üretildi |
| `compile_applet` & `lint_applet` | **GEÇTİ** | Build ve lint başarılı |

### Eksik Bağımlılıklar / Çalıştırılamayanlar
- **Docker Engine + Compose v2:** Ortamda kurulu değil; 4 konteynerli Docker koşumu yapılmadı.
- **`cargo-fuzz` + Nightly toolchain:** Ortamda kurulu değil; 4 libFuzzer hedefi çalıştırılmadı.
- **Git çalışma ağacı / Remote push:** Ortamda `.git` dizini bulunmadığı için commit oluşturulmadı, `git push origin main` yapılmadı ve yeni GitHub Actions URL/SHA üretilmedi.

---

## 6. Gerçek Testnet'e Geçmek İçin Kalan Gereksinimler

1. `crates/kyrax-node/src/main.rs` içine sürekli çalışan Noise XX TCP peer gossip/discovery döngüsünün, otomatik `ViewChange`/`NewView` round zamanlayıcısının ve kalıcı `p2p_static.key` yönetiminin bağlanması.
2. Docker Compose kurulu ortamda 4 konteynerli gerçek ağ bölünmesi, blok üretimi ve çökme/yeniden başlatma koşumunun doğrulanması.
3. Nightly `cargo-fuzz` hedeflerinin uzun süreli çalıştırılması.
4. Gerçek HSM/KMS sürücüsü (PKCS#11 / KMS), yüksek hacimli disk motoru (RocksDB/redb) ve bağımsız üçüncü taraf konsensüs/kriptografi güvenlik denetiminin tamamlanması (`RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE` bayrağı denetim öncesi kaldırılamaz).
