# KYRAX P2P Ağ Protokolü Spesifikasyonu (Taslak)

- Keşif (Discovery): Kademlia/DHT + statik bootstrap peer listesi (Phase 5)
- Kimlik Doğrulama: Transport katmanında node public key el sıkışması
- Mesaj Zarfı: `Handshake`, `NewTransactionHash`, `NewBlockHash`, `SyncRequest`, `Ping`, `Pong`
- Rate Limit / DoS: Maksimum çerçeve boyutu 2 MiB, saniye başına mesaj kotası, `chain_id` uyumsuzluğunda anında reddetme
