# KYRAX — Ağ Mimarisi, P2P Transport ve Konsensüs Akışı

**Durum:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`  
**Özet:** KYRAX ağ katmanı `Noise_XX_25519_ChaChaPoly_SHA256` karşılıklı kimlik doğrulamalı TCP tüneli, versiyonlu el sıkışma (`PROTOCOL_VERSION` + `chain_id`), çerçeve boyutu sınırı, replay önbelleği, peer hız sınırlama, gelecek mesaj tamponu ve `Prepare -> PreCommit -> Commit` BFT konsensüs döngüsünden oluşur.

---

## Yapılan işlem

- Çok düğümlü P2P çalışma zamanı (`crates/kyrax-node/src/daemon.rs`), şifreli transport (`crates/kyrax-network/src/transport.rs`), tampon/hız sınırlayıcı (`crates/kyrax-network/src/lib.rs`) ve çok turlu konsensüs (`crates/kyrax-consensus/`) arasındaki veri/mesaj sınırları belgelendi.
- Test edilen yerel 4-süreçli zincir keşif topolojisi ile hedef Docker/WAN mimarisi net olarak ayrıştırıldı.

---

## İncelenen dosyalar

- `crates/kyrax-network/src/lib.rs`
- `crates/kyrax-network/src/transport.rs`
- `crates/kyrax-consensus/src/lib.rs`
- `crates/kyrax-consensus/src/view_change.rs`
- `crates/kyrax-validator/src/lib.rs`
- `crates/kyrax-validator/src/key_manager.rs`
- `crates/kyrax-node/src/daemon.rs`

---

## Gerçekten çalıştırılan komutlar

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo test --workspace --all-features -q
cargo test --release -p kyrax-node --test four_process_p2p -- --nocapture
cargo test --release -p kyrax-node --test consensus_scenarios -- --nocapture
```

---

## Test sonuçları

### 1. Katmanlı Ağ ve Güvenlik Mimarisi

```text
[TCP Socket]
   └── decode_frame_header (max 2 MiB; 0-bayt / dev çerçeve bellek ayırmadan reddedilir)
         └── Noise_XX_25519_ChaChaPoly_SHA256 (karşılıklı X25519 statik kimlik + PeerId türetimi)
               └── Uygulama Handshake (PROTOCOL_VERSION + chain_id eşleşmesi zorunlu)
                     └── NoiseTcpReader (Mutex<PeerRateLimiter> + ReplayCache: tekrarlı kare = ReplayDetected)
                           └── NodeRuntime Event Loop
                                 ├── PeerAnnounce / PeerList -> Otomatik tam-mesh keşif & reconnect
                                 ├── BlockProposal -> proposer + Ed25519 + locked_hash kontrolü
                                 ├── ConsensusVote -> Ed25519 + chain_id + aktif validator + FutureMessageBuffer (equivocation reddi)
                                 ├── ViewChange / NewView -> RoundTimeoutDriver + select_highest_qc kilit taşıma
                                 └── SyncRequest / SyncResponse -> Doğrulanmış Commit QC ile blok eşitleme
```

### 2. Alan Ayrımı (Domain Separation) Etiketleri

- `TransactionPayload`: `KYRAX_TX_SIGN_V1`
- `ConsensusVote`: `KYRAX_CONSENSUS_VOTE_V1`
- `BlockProposal`: `KYRAX_BLOCK_PROPOSAL_V1`
- `ViewChangeMessage`: `KYRAX_VIEW_CHANGE_V1`
- `NewViewMessage`: `KYRAX_NEW_VIEW_V1`

Bu ayrım `domain_separation_isolates_all_consensus_message_digests` birim testiyle 63/63 workspace test paketinde doğrulanmıştır.

### 3. Doğrulanan vs Doğrulanmayan Topoloji

| Topoloji | Durum |
|---|---|
| 4 OS süreci (`127.0.0.1`), zincir bootstrap (`n2->n1`, `n3->n2`, `n4->n3`) -> tam mesh | **DOĞRULANDI** (`four_process_p2p`, `consensus_scenarios`) |
| Docker bridge ağı (`kyrax-devnet`, `validator-1..4`) | **DOĞRULANAMADI** (Docker yok) |
| Çoklu fiziksel host / WAN / Kademlia DHT / NAT traversal | **DOĞRULANAMADI / Henüz geliştirilmedi** |

---

## Başarısız testler

- Son çalışan tam test paketinde (`63 passed; 0 failed`) başarısız test yoktur.

---

## Eksik bağımlılıklar

- Docker Engine / Docker Compose (`kyrax-devnet` köprü ağı testi için)
- Çoklu sunucu WAN test altyapısı (Kademlia, NAT hole-punching, DNS seed doğrulaması için)

---

## Güvenlik riskleri

- **Hız Sınırı & Eclipse Koruması:** `PeerRateLimiter` saniyelik mesaj kotasını (`120 msg/s`) ve gelen eş tavanını (`64`) uygular; ancak IP alt-ağı (/24) çeşitliliği ve uzun vadeli peer itibar puanlaması henüz yoktur.
- **Düğümler Arası Tek Eş Bağlantısı Kırıcısı:** `p2p_identity.peer_id > remote_peer_id` deterministik kuralıyla eşzamanlı çift bağlantı tekleştirilir; yüksek churn altında stres testi eklenmelidir.
- **Durum:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`.

---

## Sonraki geliştirme adımları

1. Alt-ağ/ASN çeşitliliği zorunlu kılan peer yöneticisi ve Kademlia keşfi eklemek.
2. İşlem mempool P2P gossip mesajlarını (`NewTransactionHash` + tam tx talebi) `daemon.rs` olay döngüsüne bağlamak.
3. Çoklu host WAN ağında gecikme/paket kaybı altında `ViewChange` ve `SyncResponse` performansını ölçmek.
