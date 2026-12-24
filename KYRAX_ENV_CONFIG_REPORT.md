# KYRAX — Ortam Değişkenleri İnceleme ve 4-Node Yerel Devnet Yapılandırma Raporu

**Proje:** KYRAX Layer 1 Blockchain  
**Durum:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`  
**Kapsam:** Yalnızca mevcut kaynak kodun statik incelemesi, 4 ayrı `.env.example` dosyasının hazırlanması ve teknik raporlama. Mevcut Rust/Web çalışma zamanı kodu değiştirilmemiş, ortam değişkenleri otomatik uygulanmamış, `Apply`, `Publish` veya `Deploy` işlemi yapılmamıştır. Hiçbir gerçek özel anahtar, seed veya kişisel erişim token'ı üretilmemiş ve istenmemiştir.

---

## 1. İncelenen 6 Ortam Değişkeninin Özeti

| Değişken | Kodda Gerçek Durumu | Veri Tipi | 4-Node Devnet Farklılık Durumu | Gizli Anahtar Gerekli mi? | Güvenli Varsayılan Değer |
|---|---|---|---|---|---|
| `KYRAX_NODE_ID` | Doğrudan okunuyor (`main.rs`) | `String` | **Node bazında farklı olmalı** | Hayır | `"kyrax-dev-node-1"` |
| `KYRAX_NETWORK` | Doğrudan okunuyor (`main.rs`, `lib.rs`, `server.ts`) | Kısıtlı `String` | **Tüm node'larda aynı olmalı** | Hayır | `"local-devnet"` |
| `KYRAX_VALIDATOR` | **Kodda bu isimle yok; `KYRAX_VALIDATOR_MODE` kullanılıyor** (`main.rs`) | Kısıtlı `String` (`ValidatorRunMode`) | **Tüm node'larda aynı kalabilir** (`persistent-devnet`) | Hayır | `ValidatorRunMode::DevEphemeral` (`dev-ephemeral`) |
| `KYRAX_DATA_DIR` | Doğrudan okunuyor (`main.rs`, `lib.rs`) | `Option<PathBuf>` | **Node bazında kesinlikle farklı olmalı** | Hayır (dizin yolu; içinde watermark saklanır) | `./kyrax-devnet-data` |
| `KYRAX_KEY_FILE` | Doğrudan okunuyor (`main.rs`, `lib.rs`, `key_manager.rs`) | `Option<PathBuf>` (yalnızca dosya yolu) | **Node bazında kesinlikle farklı olmalı** | Hayır — kullanıcıdan anahtar/seed istenmez; yol verilir | `None` (`persistent-devnet` modunda `<KYRAX_DATA_DIR>/validator.key`) |
| `KYRAX_BOOTSTRAP_PEERS` | Doğrudan okunuyor (`main.rs`, `lib.rs`) | Virgülle ayrılmış `host:port` → `Vec<String>` | **Node bazında farklı olmalı** | Hayır | `""` (boş liste `Vec::new()`) |

> **Önemli Tespit (`KYRAX_VALIDATOR` vs `KYRAX_VALIDATOR_MODE`):**  
> Mevcut kaynak kodda `KYRAX_VALIDATOR` adında bir ortam değişkeni okunmamaktadır. Validator çalışma modunu belirleyen gerçek değişken **`KYRAX_VALIDATOR_MODE`**'dur (`crates/kyrax-node/src/main.rs:77`). Bu görev kapsamında kaynak kod değiştirilmediği için hazırlanan `.env.node1..4.example` dosyalarında çalışan değişken adı olan `KYRAX_VALIDATOR_MODE` kullanılmış ve fark açıkça not edilmiştir.

---

## 2. Değişken Bazında Detaylı Teknik Analiz

### 2.1. `KYRAX_NODE_ID`
1. **Kullanıldığı Dosya ve Fonksiyon:**
   - `crates/kyrax-node/src/main.rs` — `main()` (satır `38`, `39`, `116`)
   - `crates/kyrax-node/src/lib.rs` — `NodeConfig::node_id` alanı (`41`), `NodeConfig::local_devnet_default` (`64–66`)
   - `docker-compose.yaml` (`kyrax-validator-1..4` servisleri) ve `.env.example` (satır `24`)
2. **Beklenen Veri Tipi ve Örnek Değer:**
   - **Veri Tipi:** `String` (serbest metin tanımlayıcı; boş bırakılmamalıdır).
   - **Örnek Değer:** `"val-1"`, `"val-2"`, `"val-3"`, `"val-4"`
3. **Yerel 4-Node Devnet İçin Farklılaşma Gereksinimi:**
   - **Node bazında farklı olmalıdır.** Her doğrulayıcının loglarda, metriklerde ve eş kimliklendirmede ayrışması için `val-1`, `val-2`, `val-3`, `val-4` şeklinde benzersiz verilmelidir.
4. **Gizli Anahtar Gereksinimi:**
   - **Gerekmez.** Tamamen açık, gizli olmayan bir düğüm etiketidir.
5. **Güvenli Varsayılan Değer:**
   - `"kyrax-dev-node-1"` (`crates/kyrax-node/src/main.rs:38`).

---

### 2.2. `KYRAX_NETWORK`
1. **Kullanıldığı Dosya ve Fonksiyon:**
   - `crates/kyrax-node/src/main.rs` — `main()` (satır `42`, `49–62`, `117`)
   - `crates/kyrax-node/src/lib.rs` — `DEFAULT_NETWORK_PROFILE` (`31`), `NodeConfig::network` (`42`), `NodeConfig::apply_env_overrides` (`84–108`)
   - `server.ts` — `startServer` içindeki `/api/v1/network` rotası (satır `430`)
   - `docker-compose.yaml` ve `.env.example` (satır `28`)
2. **Beklenen Veri Tipi ve Örnek Değer:**
   - **Veri Tipi:** Kısıtlı `String` (küçük harfe çevrilip `trim()` uygulanır).
   - **İzin Verilen Değerler:** `"local-devnet"` veya `"simulated-devnet"`.
   - **Fail-Closed Davranışı:** `"mainnet"`, `"live"`, `"public-testnet"` değerleri konsensüs olgunluğu `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE` olduğu için `NodeError::ConsensusNotProductionReady` ile reddedilir (`lib.rs:99–101`). Başka bir değer ise `NodeError::InvalidConfig` üretir.
   - **Örnek Değer:** `"local-devnet"`
3. **Yerel 4-Node Devnet İçin Farklılaşma Gereksinimi:**
   - **Tüm 4 node'da aynı olmalıdır** (`"local-devnet"`). Node'ların aynı ağ profilinde kalması gerekir.
4. **Gizli Anahtar Gereksinimi:**
   - **Gerekmez.**
5. **Güvenli Varsayılan Değer:**
   - `"local-devnet"` (`DEFAULT_NETWORK_PROFILE`, `crates/kyrax-node/src/lib.rs:31`).

---

### 2.3. `KYRAX_VALIDATOR` (Kodda: `KYRAX_VALIDATOR_MODE`)
1. **Kullanıldığı Dosya ve Fonksiyon:**
   - **`KYRAX_VALIDATOR`:** Mevcut kaynak kodda bulunmamaktadır.
   - **`KYRAX_VALIDATOR_MODE`:**
     - `crates/kyrax-node/src/main.rs` — `main()` (satır `77–97`, `124`)
     - `crates/kyrax-node/src/lib.rs` — `NodeConfig::validator_mode` (`51`), `ValidatorRunMode` enum'u (`57–61`), `bootstrap_node_with_hsm` (`180–226`)
     - `docker-compose.yaml` ve `.env.example` (satır `44`)
2. **Beklenen Veri Tipi ve Örnek Değer:**
   - **Veri Tipi:** Kısıtlı `String` → `ValidatorRunMode` enum'una eşlenir:
     - `"dev-ephemeral"` → `ValidatorRunMode::DevEphemeral` (bellek içi geçici anahtar)
     - `"persistent-devnet"` → `ValidatorRunMode::PersistentDevnet` (dosya tabanlı kalıcı anahtar + `AtomicFileStorage` watermark)
     - `"production"` | `"mainnet"` → `ValidatorRunMode::ProductionValidator` (harici `HsmProvider` yoksa `MissingHsmProvider`, varsa bile `ConsensusNotProductionReady` ile fail-closed reddedilir; `lib.rs:185–193`)
     - Diğer değerler → hata loglanıp `exit(1)` ile sonlandırılır (`main.rs:92–95`).
   - **Örnek Değer:** `"persistent-devnet"`
3. **Yerel 4-Node Devnet İçin Farklılaşma Gereksinimi:**
   - **4 node'da aynı kalabilir** (`"persistent-devnet"`). Yeniden başlatma / crash / watermark kalıcılığı testleri için 4 düğümün tamamında `"persistent-devnet"` kullanılmalıdır.
4. **Gizli Anahtar Gereksinimi:**
   - **Gerekmez.** Bu değişken yalnızca çalışma modunu seçen bir bayraktır; hiçbir anahtar veya seed taşımaz.
5. **Güvenli Varsayılan Değer:**
   - `ValidatorRunMode::DevEphemeral` (`crates/kyrax-node/src/lib.rs:77` — ortam değişkeni set edilmezse bellek içi geçici devnet modunda açılır). Kalıcı 4-node devnet testleri için önerilen değer `"persistent-devnet"`tir.

---

### 2.4. `KYRAX_DATA_DIR`
1. **Kullanıldığı Dosya ve Fonksiyon:**
   - `crates/kyrax-node/src/main.rs` — `main()` (satır `68–70`, `83`)
   - `crates/kyrax-node/src/lib.rs` — `DEFAULT_NODE_STORE_FILE` (`29`), `NodeConfig::data_dir` (`49`), `NodeConfig::local_devnet_default` (`75`), `bootstrap_node_with_hsm` (`195–198`: `AtomicFileStorage::open(&data_dir.join("node_state.stg"))`)
   - `docker-compose.yaml` (`val-1-data..val-4-data:/data`) ve `.env.example` (satır `47`)
2. **Beklenen Veri Tipi ve Örnek Değer:**
   - **Veri Tipi:** `Option<PathBuf>` (dizin yolu).
   - **Örnek Değer:** `"./kyrax-devnet-data/val-1"` (Docker içinde `/data`)
3. **Yerel 4-Node Devnet İçin Farklılaşma Gereksinimi:**
   - **Node bazında kesinlikle farklı olmalıdır.** Aynı ana bilgisayarda çalışan 4 node aynı dizini paylaşırsa `node_state.stg` (`AtomicFileStorage` + `SigningWatermark`) üzerine yazılır ve düğümlerin imza yüksekliği/turu (`SigningWatermark`) durumu bozulur. Her node için ayrı dizin (`./kyrax-devnet-data/val-1`..`val-4`) veya Docker'da ayrı named volume (`val-1-data`..`val-4-data`) zorunludur.
4. **Gizli Anahtar Gereksinimi:**
   - **Gerekmez.** Değişken yalnızca dosya sistemi dizin yolunu tutar; dizin içinde konsensüs/imza watermark dosyası (`node_state.stg`) saklanır.
5. **Güvenli Varsayılan Değer:**
   - `Some(PathBuf::from("./kyrax-devnet-data"))` (`crates/kyrax-node/src/lib.rs:75`).

---

### 2.5. `KYRAX_KEY_FILE`
1. **Kullanıldığı Dosya ve Fonksiyon:**
   - `crates/kyrax-node/src/main.rs` — `main()` (satır `71–73`, `82–86`)
   - `crates/kyrax-node/src/lib.rs` — `DEFAULT_VALIDATOR_KEY_FILE` (`30`), `NodeConfig::key_file` (`50`), `NodeConfig::local_devnet_default` (`76`), `bootstrap_node_with_hsm` (`201–210`)
   - `crates/kyrax-validator/src/key_manager.rs` — `FileKeyManager::load_or_create` (`112–125`) ve `FileKeyManager::load` (`128–157`)
   - `docker-compose.yaml` (`KYRAX_KEY_FILE=/data/validator.key`) ve `.env.example` (satır `51`)
2. **Beklenen Veri Tipi ve Örnek Değer:**
   - **Veri Tipi:** `Option<PathBuf>` (anahtar dosyasının yolu; ham anahtar/seed metni **değildir**).
   - **Örnek Değer:** `"./kyrax-devnet-data/val-1/validator.key"` (Docker içinde `/data/validator.key`)
3. **Yerel 4-Node Devnet İçin Farklılaşma Gereksinimi:**
   - **Node bazında kesinlikle farklı olmalıdır.** Her validator düğümünün kendi benzersiz `KeyPair` kimliğine ve imzalama anahtarına sahip olması gerekir (`val-1/validator.key`..`val-4/validator.key`). İki düğüm aynı dosyayı paylaşırsa aynı validator kimliğiyle çifte imzalama / equivocation riski doğar.
4. **Gizli Anahtar Gereksinimi:**
   - **Kullanıcıdan özel anahtar veya seed istenmez ve ortam değişkenine gizli anahtar yazılmaz.** `KYRAX_KEY_FILE` yalnızca dosya yolunu belirtir.
   - `persistent-devnet` modunda bu yolda dosya yoksa, `FileKeyManager::load_or_create` (`key_manager.rs:112–125`) yerel işletim sistemi CSPRNG (`OsRng`) kullanarak yalnızca devnet testleri için `0o600` izinli bir dosya atomik olarak oluşturur. Oluşan `.key` dosyaları yalnızca yerel çalışma dizininde kalmalı, hiçbir zaman repo'ya veya paylaşılan ortamlara eklenmemelidir.
5. **Güvenli Varsayılan Değer:**
   - `NodeConfig`'de `None` (`lib.rs:76`). Ancak `KYRAX_VALIDATOR_MODE="persistent-devnet"` verildiğinde ve `KYRAX_KEY_FILE` boş bırakıldığında `main.rs:82–86` otomatik olarak `<KYRAX_DATA_DIR>/validator.key` yolunu atar.

---

### 2.6. `KYRAX_BOOTSTRAP_PEERS`
1. **Kullanıldığı Dosya ve Fonksiyon:**
   - `crates/kyrax-node/src/main.rs` — `main()` (satır `47`, `55`, `122`)
   - `crates/kyrax-node/src/lib.rs` — `NodeConfig::bootstrap_peers` (`47`), `NodeConfig::local_devnet_default` (`73`), `NodeConfig::apply_env_overrides` (`145–160`)
   - `docker-compose.yaml` ve `.env.example` (satır `54`)
2. **Beklenen Veri Tipi ve Örnek Değer:**
   - **Veri Tipi:** Virgülle ayrılmış `host:port` listesi (`String` olarak okunur, `apply_env_overrides` içinde `Vec<String>`'e ayrıştırılır; her girdi `:` içermeli, `:` ile başlamamalı ve `:` ile bitmemelidir — aksi hâlde `NodeError::InvalidConfig` döner).
   - **Örnek Değer:** `"127.0.0.1:26656,127.0.0.1:26666"` (Docker Compose ağında `"kyrax-validator-1:26656,kyrax-validator-2:26656"`).
3. **Yerel 4-Node Devnet İçin Farklılaşma Gereksinimi:**
   - **Node bazında farklı olmalıdır.** Aynı ana bilgisayarda port çakışmasını ve kendi kendine bağlanmayı önlemek için:
     - **Node 1:** `""` (ilk bootstrap düğümü)
     - **Node 2:** `"127.0.0.1:26656"`
     - **Node 3:** `"127.0.0.1:26656,127.0.0.1:26666"`
     - **Node 4:** `"127.0.0.1:26656,127.0.0.1:26666,127.0.0.1:26676"`
4. **Gizli Anahtar Gereksinimi:**
   - **Gerekmez.** Yalnızca P2P ağ adreslerini içerir.
5. **Güvenli Varsayılan Değer:**
   - `""` (boş liste `Vec::new()`, `crates/kyrax-node/src/lib.rs:73`).

---

## 3. Hazırlanan 4-Node `.env.example` Yapılandırma Dosyaları

Aynı yerel makinede port, veri dizini ve anahtar dosyası çakışması olmadan 4 bağımsız düğümü temsil etmek üzere dört ayrı örnek yapılandırma dosyası oluşturulmuş ve `docker-compose.yaml` / `crates/kyrax-node/src/main.rs` ile hizalanmıştır (hiçbiri otomatik uygulanmamıştır):

| Düğüm | Dosya | `KYRAX_NODE_ID` | `KYRAX_DATA_DIR` | `KYRAX_KEY_FILE` | `KYRAX_P2P_BIND` / `RPC` / `METRICS` | `KYRAX_SERVE_METRICS` | `KYRAX_BOOTSTRAP_PEERS` |
|---|---|---|---|---|---|---|---|
| **Node 1** | `devnet/.env.node1.example` | `val-1` | `./kyrax-devnet-data/val-1` | `./kyrax-devnet-data/val-1/validator.key` | `127.0.0.1:26656` / `26657` / `9101` | `"1"` | `""` |
| **Node 2** | `devnet/.env.node2.example` | `val-2` | `./kyrax-devnet-data/val-2` | `./kyrax-devnet-data/val-2/validator.key` | `127.0.0.1:26666` / `26667` / `9102` | `"1"` | `127.0.0.1:26656` |
| **Node 3** | `devnet/.env.node3.example` | `val-3` | `./kyrax-devnet-data/val-3` | `./kyrax-devnet-data/val-3/validator.key` | `127.0.0.1:26676` / `26677` / `9103` | `"1"` | `127.0.0.1:26656,127.0.0.1:26666` |
| **Node 4** | `devnet/.env.node4.example` | `val-4` | `./kyrax-devnet-data/val-4` | `./kyrax-devnet-data/val-4/validator.key` | `127.0.0.1:26686` / `26687` / `9104` | `"1"` | `127.0.0.1:26656,127.0.0.1:26666,127.0.0.1:26676` |

*(Ortak değerler: `KYRAX_NETWORK="local-devnet"`, `KYRAX_VALIDATOR_MODE="persistent-devnet"`, `KYRAX_CHAIN_ID="kyrax-local-devnet-0"`, `KYRAX_LOG_LEVEL="info"`.)*

---

## 4. Dört Dosya Denetim Bulguları ve Docker Compose Karşılaştırması

### 4.1. Tespit Edilen ve Düzeltilen Eksiklik / Tutarsızlıklar
1. **Eksik `KYRAX_SERVE_METRICS="1"` Ayarı Düzeltildi:**  
   `crates/kyrax-node/src/main.rs:133` yalnızca `KYRAX_SERVE_METRICS == "1"` olduğunda Prometheus HTTP dinleyicisini başlatmaktadır ve `docker-compose.yaml` tüm doğrulayıcılarda `KYRAX_SERVE_METRICS=1` tanımlamaktadır. İlk taslakta `KYRAX_METRICS_BIND` tanımlanmasına rağmen `KYRAX_SERVE_METRICS` eksikti; dört `.env.node{1..4}.example` dosyasına da `KYRAX_SERVE_METRICS="1"` eklenerek `docker-compose.yaml` ve `main.rs` ile tam hizalama sağlandı.
2. **Dil Tutarsızlığı Yorumu Düzeltildi:**  
   Dört dosyadaki `# Dosya yolu only; ...` yorum satırı `# Yalnızca dosya yolu; ...` biçiminde düzeltildi.
3. **`KYRAX_VALIDATOR` → `KYRAX_VALIDATOR_MODE` Doğrulaması:**  
   Dört dosyanın tamamında kaynak kodda (`main.rs:77`) fiilen okunan `KYRAX_VALIDATOR_MODE="persistent-devnet"` değişkeninin kullanıldığı teyit edildi.

### 4.2. Çakışma, Bootstrap Peer ve Anahtar Bağımsızlığı Kontrolleri
- **Port Çakışması Yok:** P2P (`26656`, `26666`, `26676`, `26686`), RPC (`26657`, `26667`, `26677`, `26687`), Metrics (`9101`–`9104`) ve Web Portal (`3000`) portlarının tamamı benzersizdir.
- **Dosya Yolu Çakışması Yok:** Her node ayrı veri dizinine (`./kyrax-devnet-data/val-1..4`) ve ayrı anahtar dosyası yoluna (`./kyrax-devnet-data/val-1..4/validator.key`) sahiptir; `node_state.stg` (`SigningWatermark`) ve `validator.key` dosyaları birbirinden tamamen izoledir.
- **Bootstrap Peer Doğruluğu:** Node 1 boş (`""`) bırakılarak kendi kendine bağlanmaz; Node 2 (`26656`), Node 3 (`26656,26666`) ve Node 4 (`26656,26666,26676`) yalnızca kendilerinden önceki düğümlerin gerçek `KYRAX_P2P_BIND` adreslerine bağlanır.
- **Gizli Değer Kontrolü:** Dosyaların hiçbirinde gerçek özel anahtar, seed cümlesi veya kişisel token bulunmamaktadır; yalnızca dosya sistemi yolu (`KYRAX_KEY_FILE`) belirtilir.

### 4.3. `docker-compose.yaml` ile Değişken Bazında Karşılaştırma

| Değişken | `docker-compose.yaml` (`kyrax-validator-1..4`) | `devnet/.env.node1..4.example` (Yerel Host) | Uyum Durumu |
|---|---|---|---|
| `KYRAX_NODE_ID` | `val-1` .. `val-4` | `val-1` .. `val-4` | Birebir uyumlu |
| `KYRAX_NETWORK` | `local-devnet` | `local-devnet` | Birebir uyumlu |
| `KYRAX_CHAIN_ID` | `kyrax-local-devnet-0` | `kyrax-local-devnet-0` | Birebir uyumlu |
| `KYRAX_VALIDATOR_MODE` | `persistent-devnet` | `persistent-devnet` | Birebir uyumlu |
| `KYRAX_DATA_DIR` | `/data` *(ayrı hacimler: `val-1-data..val-4-data`)* | `./kyrax-devnet-data/val-1..4` | Ortama göre eşdeğer ve izole |
| `KYRAX_KEY_FILE` | `/data/validator.key` *(ayrı hacimlerde)* | `./kyrax-devnet-data/val-1..4/validator.key` | Ortama göre eşdeğer ve izole |
| `KYRAX_P2P_BIND` | İç `0.0.0.0:26656` / Host `26656,26666,26676,26686` | `127.0.0.1:26656,26666,26676,26686` | Host portları birebir uyumlu |
| `KYRAX_RPC_BIND` | İç `0.0.0.0:26657` / Host `26657,26667,26677,26687` | `127.0.0.1:26657,26667,26677,26687` | Host portları birebir uyumlu |
| `KYRAX_METRICS_BIND` | İç `0.0.0.0:9100` / Host `9101..9104` | `127.0.0.1:9101..9104` | Host portları birebir uyumlu |
| `KYRAX_SERVE_METRICS` | `1` | `1` *(denetimde eklendi)* | Birebir uyumlu |
| `KYRAX_LOG_LEVEL` | `info` | `info` | Birebir uyumlu |
| `KYRAX_BOOTSTRAP_PEERS` | `kyrax-validator-1..3:26656` *(Docker DNS)* | `127.0.0.1:26656..26676` *(loopback)* | Ağ katmanına göre eşdeğer |

---

## 5. Güvenlik Notları
- Bu dosyaların hiçbiri otomatik yüklenmez veya uygulanmaz.
- Üretim (`production` / `mainnet`) ve halka açık ağ profilleri (`mainnet`, `live`, `public-testnet`) `crates/kyrax-node/src/lib.rs` içinde fail-closed biçimde engellenmiştir (`RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`).
- `.env.node*.example` dosyalarına hiçbir zaman gerçek özel anahtar, seed cümlesi veya erişim token'ı yazılmamalıdır.
