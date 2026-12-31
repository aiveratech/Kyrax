//! # kyrax-network::transport
//!
//! Concrete encrypted P2P transport using **TCP (`tokio::net`) + Noise XX
//! (`Noise_XX_25519_ChaChaPoly_SHA256` via pure-Rust `snow`)**.
//!
//! ## Transport Selection: TCP + Noise XX vs QUIC
//! | Criterion | TCP + Noise XX (`tokio` + `snow`) — **SELECTED** | QUIC (`quinn` + TLS 1.3) |
//! |---|---|---|
//! | Firewall / Docker / NAT compatibility | High (standard TCP ports, works reliably in restricted devnet/institutional networks) | Moderate (UDP occasionally blocked or throttled) |
//! | Dependency & audit surface | Pure-Rust `snow` (no OpenSSL/C build chain); matches existing `tokio` runtime | Larger crate graph (`quinn`, `rustls`, UDP socket layers) |
//! | Handshake security | Noise XX mutual authentication, forward secrecy, static-key `PeerId` binding | TLS 1.3 mutual auth (requires X.509 certificate plumbing) |
//! | Multiplexing / HoL blocking | Single ordered stream per peer (acceptable for compact consensus envelopes) | Native multi-stream multiplexing & 0-RTT migration |
//!
//! **Rationale:** For KYRAX Phase C/D devnet and testnet readiness, TCP + Noise XX provides
//! deterministic, minimal-dependency encrypted peer authentication with zero C/OpenSSL coupling.
//! QUIC can be re-evaluated behind the same `PeerNetwork` boundary if multi-stream block-sync
//! head-of-line blocking becomes measurable under WAN load.

use crate::{
    validate_frame_size, NetworkError, NetworkMessage, PeerId, PeerRateLimiter, RateLimitPolicy,
};
use bincode::Options;
use kyrax_types::{BlockHeight, ChainId};
use sha2::{Digest, Sha256};
use snow::params::NoiseParams;
use snow::{Builder, TransportState};
use std::collections::{BTreeSet, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;

/// Current wire protocol version validated during encrypted post-Noise handshake.
/// v2: header-bound `SyncResponse` (`header_round`, `prev_block_hash`, `proposer`) and
/// `BlockProposal` (`prev_block_hash`, `header_round`, `header_proposer`).
pub const PROTOCOL_VERSION: u16 = 2;

/// Noise XX cipher suite using standard peer-reviewed primitives (Curve25519, ChaCha20-Poly1305, SHA-256).
pub const NOISE_PATTERN: &str = "Noise_XX_25519_ChaChaPoly_SHA256";

/// Maximum plaintext bytes per single Noise transport chunk (leaves headroom for 16B AEAD tag <= 65,535B).
pub const NOISE_MAX_CHUNK_BYTES: usize = 65_000;

/// Maximum Noise wire frame size allowed by the Noise Protocol specification.
pub const NOISE_MAX_WIRE_FRAME: usize = 65_535;

/// Default connection, handshake, and frame I/O timeout bounds.
#[derive(Clone, Debug)]
pub struct TransportConfig {
    pub chain_id: ChainId,
    pub best_height: BlockHeight,
    pub rate_limit: RateLimitPolicy,
    pub io_timeout: Duration,
    pub replay_cache_capacity: usize,
}

impl TransportConfig {
    pub fn devnet_default(chain_id: ChainId) -> Self {
        Self {
            chain_id,
            best_height: 0,
            rate_limit: RateLimitPolicy::default(),
            io_timeout: Duration::from_secs(5),
            replay_cache_capacity: 4096,
        }
    }
}

/// Decodes a 4-byte big-endian frame length header and validates it against `max_payload_bytes`
/// BEFORE any heap allocation occurs.
pub fn decode_frame_header(
    header: [u8; 4],
    max_payload_bytes: usize,
) -> Result<usize, NetworkError> {
    let len = u32::from_be_bytes(header) as usize;
    if len == 0 {
        return Err(NetworkError::Serialization("empty network frame".into()));
    }
    if len > max_payload_bytes {
        return Err(NetworkError::PayloadTooLarge {
            max_bytes: max_payload_bytes,
            actual_bytes: len,
        });
    }
    Ok(len)
}

/// Derives a collision-resistant `PeerId` from a peer's authenticated Noise static public key.
pub fn derive_peer_id(remote_static_pubkey: &[u8]) -> PeerId {
    let mut hasher = Sha256::new();
    hasher.update(b"KYRAX_PEER_ID_V1");
    hasher.update(remote_static_pubkey);
    let digest = hasher.finalize();
    let hex: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
    PeerId(format!("peer_{hex}"))
}

/// Bounded FIFO replay-detection cache storing SHA-256 digests of recently accepted frames.
pub struct ReplayCache {
    capacity: usize,
    order: VecDeque<[u8; 32]>,
    seen: BTreeSet<[u8; 32]>,
}

impl ReplayCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            order: VecDeque::new(),
            seen: BTreeSet::new(),
        }
    }

    /// Returns `Ok(())` and records the digest if unseen; returns `Err(ReplayDetected)` otherwise.
    pub fn check_and_record(&mut self, payload: &[u8]) -> Result<(), NetworkError> {
        let digest_vec = Sha256::digest(payload);
        let mut digest = [0u8; 32];
        digest.copy_from_slice(&digest_vec);

        if self.seen.contains(&digest) {
            return Err(NetworkError::ReplayDetected);
        }
        if self.order.len() >= self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.seen.remove(&oldest);
            }
        }
        self.seen.insert(digest);
        self.order.push_back(digest);
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
}

/// Generates a Curve25519 static keypair for Noise XX peer transport authentication.
pub fn generate_noise_static_keypair() -> Result<snow::Keypair, NetworkError> {
    let params: NoiseParams = NOISE_PATTERN
        .parse()
        .map_err(|e: snow::Error| NetworkError::Noise(e.to_string()))?;
    Builder::new(params)
        .generate_keypair()
        .map_err(|e| NetworkError::Noise(e.to_string()))
}

fn current_unix_sec() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

async fn write_raw_frame<W: AsyncWrite + Unpin>(
    stream: &mut W,
    data: &[u8],
    max_len: usize,
    io_timeout: Duration,
) -> Result<(), NetworkError> {
    validate_frame_size(
        &RateLimitPolicy {
            max_messages_per_sec: u32::MAX,
            max_payload_bytes: max_len,
            max_inbound_peers: usize::MAX,
        },
        data.len(),
    )?;
    let len_u32 = u32::try_from(data.len()).map_err(|_| NetworkError::PayloadTooLarge {
        max_bytes: max_len,
        actual_bytes: data.len(),
    })?;
    let fut = async {
        stream.write_all(&len_u32.to_be_bytes()).await?;
        stream.write_all(data).await?;
        stream.flush().await?;
        Ok::<(), std::io::Error>(())
    };
    timeout(io_timeout, fut)
        .await
        .map_err(|_| NetworkError::Timeout)?
        .map_err(|e| NetworkError::Io(e.to_string()))
}

async fn read_raw_frame<R: AsyncRead + Unpin>(
    stream: &mut R,
    max_len: usize,
    io_timeout: Duration,
) -> Result<Vec<u8>, NetworkError> {
    let mut header = [0u8; 4];
    timeout(io_timeout, stream.read_exact(&mut header))
        .await
        .map_err(|_| NetworkError::Timeout)?
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::UnexpectedEof {
                NetworkError::ConnectionClosed
            } else {
                NetworkError::Io(e.to_string())
            }
        })?;
    let frame_len = decode_frame_header(header, max_len)?;
    let mut buf = vec![0u8; frame_len];
    timeout(io_timeout, stream.read_exact(&mut buf))
        .await
        .map_err(|_| NetworkError::Timeout)?
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::UnexpectedEof {
                NetworkError::ConnectionClosed
            } else {
                NetworkError::Io(e.to_string())
            }
        })?;
    Ok(buf)
}

fn serialize_message(msg: &NetworkMessage, max_bytes: usize) -> Result<Vec<u8>, NetworkError> {
    let bytes = bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(max_bytes as u64)
        .serialize(msg)
        .map_err(|e| NetworkError::Serialization(e.to_string()))?;
    if bytes.len() > max_bytes {
        return Err(NetworkError::PayloadTooLarge {
            max_bytes,
            actual_bytes: bytes.len(),
        });
    }
    Ok(bytes)
}

fn deserialize_message(bytes: &[u8], max_bytes: usize) -> Result<NetworkMessage, NetworkError> {
    if bytes.len() > max_bytes {
        return Err(NetworkError::PayloadTooLarge {
            max_bytes,
            actual_bytes: bytes.len(),
        });
    }
    bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(max_bytes as u64)
        .deserialize(bytes)
        .map_err(|e| NetworkError::Serialization(e.to_string()))
}

/// Encrypted, mutually authenticated peer session over TCP + Noise XX.
pub struct NoiseTcpConnection {
    stream: TcpStream,
    noise: TransportState,
    peer_id: PeerId,
    peer_addr: SocketAddr,
    remote_best_height: BlockHeight,
    config: TransportConfig,
    replay_cache: ReplayCache,
}

/// Concurrent reader half of a split `NoiseTcpConnection`.
pub struct NoiseTcpReader {
    stream: OwnedReadHalf,
    noise: Arc<Mutex<TransportState>>,
    peer_id: PeerId,
    peer_addr: SocketAddr,
    remote_best_height: BlockHeight,
    config: TransportConfig,
    replay_cache: ReplayCache,
}

/// Concurrent writer half of a split `NoiseTcpConnection`.
pub struct NoiseTcpWriter {
    stream: OwnedWriteHalf,
    noise: Arc<Mutex<TransportState>>,
    peer_id: PeerId,
    peer_addr: SocketAddr,
    config: TransportConfig,
}

impl NoiseTcpReader {
    pub fn peer_id(&self) -> &PeerId {
        &self.peer_id
    }

    pub fn peer_addr(&self) -> SocketAddr {
        self.peer_addr
    }

    pub fn remote_best_height(&self) -> BlockHeight {
        self.remote_best_height
    }

    /// Receives, decrypts, rate-limits, replay-checks, and deserializes one `NetworkMessage`.
    pub async fn recv_message(
        &mut self,
        rate_limiter: Option<&Mutex<PeerRateLimiter>>,
    ) -> Result<NetworkMessage, NetworkError> {
        let len_bytes = self.recv_encrypted_chunk().await?;
        let header: [u8; 4] = len_bytes
            .try_into()
            .map_err(|_| NetworkError::Serialization("invalid encrypted length header".into()))?;
        let total_len = decode_frame_header(header, self.config.rate_limit.max_payload_bytes)?;

        if let Some(limiter) = rate_limiter {
            let rate_res = {
                let mut guard = limiter
                    .lock()
                    .map_err(|_| NetworkError::Io("rate limiter lock poisoned".into()))?;
                guard.check_message(&self.peer_id, current_unix_sec())
            };
            if let Err(err) = rate_res {
                self.discard_chunks(total_len).await?;
                return Err(err);
            }
        }

        let mut plaintext = Vec::with_capacity(total_len.min(NOISE_MAX_CHUNK_BYTES));
        while plaintext.len() < total_len {
            let chunk = self.recv_encrypted_chunk().await?;
            if chunk.is_empty() || plaintext.len() + chunk.len() > total_len {
                return Err(NetworkError::Serialization(
                    "malformed chunked payload length".into(),
                ));
            }
            plaintext.extend_from_slice(&chunk);
        }

        self.replay_cache.check_and_record(&plaintext)?;
        deserialize_message(&plaintext, self.config.rate_limit.max_payload_bytes)
    }

    async fn discard_chunks(&mut self, total_len: usize) -> Result<(), NetworkError> {
        let mut discarded = 0usize;
        while discarded < total_len {
            let chunk = self.recv_encrypted_chunk().await?;
            if chunk.is_empty() || discarded + chunk.len() > total_len {
                return Err(NetworkError::Serialization(
                    "malformed chunked payload length".into(),
                ));
            }
            discarded += chunk.len();
        }
        Ok(())
    }

    async fn recv_encrypted_chunk(&mut self) -> Result<Vec<u8>, NetworkError> {
        let cipher = read_raw_frame(
            &mut self.stream,
            NOISE_MAX_WIRE_FRAME,
            self.config.io_timeout,
        )
        .await?;
        let mut plain = vec![0u8; cipher.len()];
        let read_len = {
            let mut guard = self
                .noise
                .lock()
                .map_err(|_| NetworkError::Noise("noise state lock poisoned".into()))?;
            guard
                .read_message(&cipher, &mut plain)
                .map_err(|e| NetworkError::Noise(e.to_string()))?
        };
        plain.truncate(read_len);
        Ok(plain)
    }
}

impl NoiseTcpWriter {
    pub fn peer_id(&self) -> &PeerId {
        &self.peer_id
    }

    pub fn peer_addr(&self) -> SocketAddr {
        self.peer_addr
    }

    pub async fn send_message(&mut self, msg: &NetworkMessage) -> Result<(), NetworkError> {
        let plaintext = serialize_message(msg, self.config.rate_limit.max_payload_bytes)?;
        let total_len =
            u32::try_from(plaintext.len()).map_err(|_| NetworkError::PayloadTooLarge {
                max_bytes: self.config.rate_limit.max_payload_bytes,
                actual_bytes: plaintext.len(),
            })?;

        self.send_encrypted_chunk(&total_len.to_be_bytes()).await?;
        for chunk in plaintext.chunks(NOISE_MAX_CHUNK_BYTES) {
            self.send_encrypted_chunk(chunk).await?;
        }
        Ok(())
    }

    async fn send_encrypted_chunk(&mut self, chunk: &[u8]) -> Result<(), NetworkError> {
        if chunk.len() > NOISE_MAX_CHUNK_BYTES {
            return Err(NetworkError::PayloadTooLarge {
                max_bytes: NOISE_MAX_CHUNK_BYTES,
                actual_bytes: chunk.len(),
            });
        }
        let (cipher, written) = {
            let mut cipher = vec![0u8; chunk.len() + 64];
            let mut guard = self
                .noise
                .lock()
                .map_err(|_| NetworkError::Noise("noise state lock poisoned".into()))?;
            let written = guard
                .write_message(chunk, &mut cipher)
                .map_err(|e| NetworkError::Noise(e.to_string()))?;
            (cipher, written)
        };
        write_raw_frame(
            &mut self.stream,
            &cipher[..written],
            NOISE_MAX_WIRE_FRAME,
            self.config.io_timeout,
        )
        .await
    }
}

impl NoiseTcpConnection {
    pub fn peer_id(&self) -> &PeerId {
        &self.peer_id
    }

    pub fn peer_addr(&self) -> SocketAddr {
        self.peer_addr
    }

    pub fn remote_best_height(&self) -> BlockHeight {
        self.remote_best_height
    }

    /// Splits this connection into concurrent reader and writer halves for full-duplex P2P tasks.
    pub fn into_split(self) -> (NoiseTcpReader, NoiseTcpWriter) {
        let (read_half, write_half) = self.stream.into_split();
        let noise = Arc::new(Mutex::new(self.noise));
        let reader = NoiseTcpReader {
            stream: read_half,
            noise: Arc::clone(&noise),
            peer_id: self.peer_id.clone(),
            peer_addr: self.peer_addr,
            remote_best_height: self.remote_best_height,
            config: self.config.clone(),
            replay_cache: self.replay_cache,
        };
        let writer = NoiseTcpWriter {
            stream: write_half,
            noise,
            peer_id: self.peer_id,
            peer_addr: self.peer_addr,
            config: self.config,
        };
        (reader, writer)
    }

    /// Encrypts and transmits a `NetworkMessage` using length-prefixed Noise chunks.
    pub async fn send_message(&mut self, msg: &NetworkMessage) -> Result<(), NetworkError> {
        let plaintext = serialize_message(msg, self.config.rate_limit.max_payload_bytes)?;
        let total_len =
            u32::try_from(plaintext.len()).map_err(|_| NetworkError::PayloadTooLarge {
                max_bytes: self.config.rate_limit.max_payload_bytes,
                actual_bytes: plaintext.len(),
            })?;

        // Send logical payload length inside an encrypted Noise frame first so receiver
        // enforces `max_payload_bytes` before allocating reassembly memory.
        self.send_encrypted_chunk(&total_len.to_be_bytes()).await?;
        for chunk in plaintext.chunks(NOISE_MAX_CHUNK_BYTES) {
            self.send_encrypted_chunk(chunk).await?;
        }
        Ok(())
    }

    /// Receives, decrypts, rate-limits, replay-checks, and deserializes a `NetworkMessage`.
    pub async fn recv_message(
        &mut self,
        rate_limiter: Option<&mut PeerRateLimiter>,
    ) -> Result<NetworkMessage, NetworkError> {
        let len_bytes = self.recv_encrypted_chunk().await?;
        let header: [u8; 4] = len_bytes
            .try_into()
            .map_err(|_| NetworkError::Serialization("invalid encrypted length header".into()))?;
        let total_len = decode_frame_header(header, self.config.rate_limit.max_payload_bytes)?;

        if let Some(limiter) = rate_limiter {
            if let Err(err) = limiter.check_message(&self.peer_id, current_unix_sec()) {
                self.discard_chunks(total_len).await?;
                return Err(err);
            }
        }

        let mut plaintext = Vec::with_capacity(total_len.min(NOISE_MAX_CHUNK_BYTES));
        while plaintext.len() < total_len {
            let chunk = self.recv_encrypted_chunk().await?;
            if chunk.is_empty() || plaintext.len() + chunk.len() > total_len {
                return Err(NetworkError::Serialization(
                    "malformed chunked payload length".into(),
                ));
            }
            plaintext.extend_from_slice(&chunk);
        }

        self.replay_cache.check_and_record(&plaintext)?;
        deserialize_message(&plaintext, self.config.rate_limit.max_payload_bytes)
    }

    async fn discard_chunks(&mut self, total_len: usize) -> Result<(), NetworkError> {
        let mut discarded = 0usize;
        while discarded < total_len {
            let chunk = self.recv_encrypted_chunk().await?;
            if chunk.is_empty() || discarded + chunk.len() > total_len {
                return Err(NetworkError::Serialization(
                    "malformed chunked payload length".into(),
                ));
            }
            discarded += chunk.len();
        }
        Ok(())
    }

    async fn send_encrypted_chunk(&mut self, chunk: &[u8]) -> Result<(), NetworkError> {
        if chunk.len() > NOISE_MAX_CHUNK_BYTES {
            return Err(NetworkError::PayloadTooLarge {
                max_bytes: NOISE_MAX_CHUNK_BYTES,
                actual_bytes: chunk.len(),
            });
        }
        let mut cipher = vec![0u8; chunk.len() + 64];
        let written = self
            .noise
            .write_message(chunk, &mut cipher)
            .map_err(|e| NetworkError::Noise(e.to_string()))?;
        write_raw_frame(
            &mut self.stream,
            &cipher[..written],
            NOISE_MAX_WIRE_FRAME,
            self.config.io_timeout,
        )
        .await
    }

    async fn recv_encrypted_chunk(&mut self) -> Result<Vec<u8>, NetworkError> {
        let cipher = read_raw_frame(
            &mut self.stream,
            NOISE_MAX_WIRE_FRAME,
            self.config.io_timeout,
        )
        .await?;
        let mut plain = vec![0u8; cipher.len()];
        let read_len = self
            .noise
            .read_message(&cipher, &mut plain)
            .map_err(|e| NetworkError::Noise(e.to_string()))?;
        plain.truncate(read_len);
        Ok(plain)
    }

    async fn exchange_app_handshake(&mut self, is_initiator: bool) -> Result<(), NetworkError> {
        let local = NetworkMessage::Handshake {
            protocol_version: PROTOCOL_VERSION,
            chain_id: self.config.chain_id.clone(),
            best_height: self.config.best_height,
        };
        let remote = if is_initiator {
            self.send_message(&local).await?;
            self.recv_message(None).await?
        } else {
            let msg = self.recv_message(None).await?;
            self.send_message(&local).await?;
            msg
        };

        match remote {
            NetworkMessage::Handshake {
                protocol_version,
                chain_id,
                best_height,
            } => {
                if protocol_version != PROTOCOL_VERSION {
                    return Err(NetworkError::ProtocolVersionMismatch);
                }
                if chain_id != self.config.chain_id {
                    return Err(NetworkError::ChainIdMismatch);
                }
                self.remote_best_height = best_height;
                Ok(())
            }
            _ => Err(NetworkError::PeerAuthFailed),
        }
    }
}

/// Encrypted TCP listener performing mutual Noise XX authentication and `chain_id` verification.
pub struct NoiseTcpListener {
    listener: TcpListener,
    local_static_private: Vec<u8>,
    config: TransportConfig,
}

impl NoiseTcpListener {
    pub async fn bind(
        bind_addr: &str,
        local_static_private: Vec<u8>,
        config: TransportConfig,
    ) -> Result<Self, NetworkError> {
        let listener = TcpListener::bind(bind_addr)
            .await
            .map_err(|e| NetworkError::Io(e.to_string()))?;
        Ok(Self {
            listener,
            local_static_private,
            config,
        })
    }

    pub fn local_addr(&self) -> Result<SocketAddr, NetworkError> {
        self.listener
            .local_addr()
            .map_err(|e| NetworkError::Io(e.to_string()))
    }

    /// Accepts a raw inbound TCP socket without blocking the accept loop on Noise handshakes.
    pub async fn accept_raw(&self) -> Result<(TcpStream, SocketAddr), NetworkError> {
        self.listener
            .accept()
            .await
            .map_err(|e| NetworkError::Io(e.to_string()))
    }

    /// Executes the Noise XX responder handshake and app handshake under a single total deadline.
    pub async fn complete_handshake(
        &self,
        mut stream: TcpStream,
        peer_addr: SocketAddr,
    ) -> Result<NoiseTcpConnection, NetworkError> {
        let handshake_timeout = self.config.io_timeout.saturating_mul(2);
        let fut = async {
            let params: NoiseParams = NOISE_PATTERN
                .parse()
                .map_err(|e: snow::Error| NetworkError::Noise(e.to_string()))?;
            let mut hs = Builder::new(params)
                .local_private_key(&self.local_static_private)
                .build_responder()
                .map_err(|e| NetworkError::Noise(e.to_string()))?;

            let mut buf = vec![0u8; NOISE_MAX_WIRE_FRAME];

            // <- e
            let m1 =
                read_raw_frame(&mut stream, NOISE_MAX_WIRE_FRAME, self.config.io_timeout).await?;
            hs.read_message(&m1, &mut buf)
                .map_err(|e| NetworkError::Noise(e.to_string()))?;

            // -> e, ee, s, es
            let len2 = hs
                .write_message(&[], &mut buf)
                .map_err(|e| NetworkError::Noise(e.to_string()))?;
            write_raw_frame(
                &mut stream,
                &buf[..len2],
                NOISE_MAX_WIRE_FRAME,
                self.config.io_timeout,
            )
            .await?;

            // <- s, se
            let m3 =
                read_raw_frame(&mut stream, NOISE_MAX_WIRE_FRAME, self.config.io_timeout).await?;
            hs.read_message(&m3, &mut buf)
                .map_err(|e| NetworkError::Noise(e.to_string()))?;

            let remote_static = hs.get_remote_static().ok_or(NetworkError::PeerAuthFailed)?;
            let peer_id = derive_peer_id(remote_static);
            let noise = hs
                .into_transport_mode()
                .map_err(|e| NetworkError::Noise(e.to_string()))?;

            let mut conn = NoiseTcpConnection {
                stream,
                noise,
                peer_id,
                peer_addr,
                remote_best_height: 0,
                replay_cache: ReplayCache::new(self.config.replay_cache_capacity),
                config: self.config.clone(),
            };
            conn.exchange_app_handshake(false).await?;
            Ok::<NoiseTcpConnection, NetworkError>(conn)
        };
        timeout(handshake_timeout, fut)
            .await
            .map_err(|_| NetworkError::Timeout)?
    }

    /// Accepts one inbound TCP connection and executes Noise XX responder handshake + app handshake.
    pub async fn accept(&self) -> Result<NoiseTcpConnection, NetworkError> {
        let (stream, peer_addr) = self.accept_raw().await?;
        self.complete_handshake(stream, peer_addr).await
    }
}

/// Dials a peer over TCP and executes Noise XX initiator handshake + `chain_id` verification.
pub async fn dial_noise_tcp(
    target: SocketAddr,
    local_static_private: &[u8],
    config: TransportConfig,
) -> Result<NoiseTcpConnection, NetworkError> {
    let mut stream = timeout(config.io_timeout, TcpStream::connect(target))
        .await
        .map_err(|_| NetworkError::Timeout)?
        .map_err(|e| NetworkError::Io(e.to_string()))?;
    let peer_addr = stream
        .peer_addr()
        .map_err(|e| NetworkError::Io(e.to_string()))?;

    let params: NoiseParams = NOISE_PATTERN
        .parse()
        .map_err(|e: snow::Error| NetworkError::Noise(e.to_string()))?;
    let mut hs = Builder::new(params)
        .local_private_key(local_static_private)
        .build_initiator()
        .map_err(|e| NetworkError::Noise(e.to_string()))?;

    let mut buf = vec![0u8; NOISE_MAX_WIRE_FRAME];

    // -> e
    let len1 = hs
        .write_message(&[], &mut buf)
        .map_err(|e| NetworkError::Noise(e.to_string()))?;
    write_raw_frame(
        &mut stream,
        &buf[..len1],
        NOISE_MAX_WIRE_FRAME,
        config.io_timeout,
    )
    .await?;

    // <- e, ee, s, es
    let m2 = read_raw_frame(&mut stream, NOISE_MAX_WIRE_FRAME, config.io_timeout).await?;
    hs.read_message(&m2, &mut buf)
        .map_err(|e| NetworkError::Noise(e.to_string()))?;

    // -> s, se
    let len3 = hs
        .write_message(&[], &mut buf)
        .map_err(|e| NetworkError::Noise(e.to_string()))?;
    write_raw_frame(
        &mut stream,
        &buf[..len3],
        NOISE_MAX_WIRE_FRAME,
        config.io_timeout,
    )
    .await?;

    let remote_static = hs.get_remote_static().ok_or(NetworkError::PeerAuthFailed)?;
    let peer_id = derive_peer_id(remote_static);
    let noise = hs
        .into_transport_mode()
        .map_err(|e| NetworkError::Noise(e.to_string()))?;

    let mut conn = NoiseTcpConnection {
        stream,
        noise,
        peer_id,
        peer_addr,
        remote_best_height: 0,
        replay_cache: ReplayCache::new(config.replay_cache_capacity),
        config,
    };
    conn.exchange_app_handshake(true).await?;
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FutureMessageBuffer;
    use kyrax_consensus::{
        ConsensusVote, QuorumModel, SignedConsensusVote, ValidatorInfo, VotePhase,
    };
    use kyrax_cryptography::KeyPair;
    use kyrax_types::Hash256;

    fn test_chain_id() -> ChainId {
        ChainId::new("kyrax-local-devnet-0").unwrap()
    }

    fn sign_vote(
        chain_id: &ChainId,
        kp: &KeyPair,
        height: u64,
        round: u64,
        byte: u8,
    ) -> SignedConsensusVote {
        SignedConsensusVote::sign_with(
            ConsensusVote {
                chain_id: chain_id.clone(),
                height,
                round,
                phase: VotePhase::Prepare,
                block_hash: Hash256::from_bytes([byte; 32]),
                voter: kp.public_key().derive_address(),
            },
            kp,
        )
        .unwrap()
    }

    #[test]
    fn frame_header_rejects_zero_and_oversized_before_alloc() {
        assert_eq!(
            decode_frame_header(0u32.to_be_bytes(), 1024),
            Err(NetworkError::Serialization("empty network frame".into()))
        );
        assert!(matches!(
            decode_frame_header(2048u32.to_be_bytes(), 1024),
            Err(NetworkError::PayloadTooLarge {
                max_bytes: 1024,
                actual_bytes: 2048
            })
        ));
        assert_eq!(decode_frame_header(512u32.to_be_bytes(), 1024), Ok(512));

        // Deterministic seeded pseudo-random header stress check (no external fuzz dep required)
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        for _ in 0..5_000 {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let bytes = ((state >> 32) as u32).to_be_bytes();
            let raw_len = u32::from_be_bytes(bytes) as usize;
            let res = decode_frame_header(bytes, 4096);
            if raw_len == 0 || raw_len > 4096 {
                assert!(res.is_err());
            } else {
                assert_eq!(res, Ok(raw_len));
            }
        }
    }

    #[tokio::test]
    async fn noise_tcp_mutual_auth_vote_exchange_replay_and_buffer_guard() {
        let chain_id = test_chain_id();
        let kp_a = generate_noise_static_keypair().unwrap();
        let kp_b = generate_noise_static_keypair().unwrap();
        let cfg_server = TransportConfig::devnet_default(chain_id.clone());
        let cfg_client = TransportConfig::devnet_default(chain_id.clone());

        let listener = NoiseTcpListener::bind("127.0.0.1:0", kp_a.private.clone(), cfg_server)
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();

        let keys: Vec<KeyPair> = (0..4).map(|_| KeyPair::generate()).collect();
        let model = QuorumModel::new(
            keys.iter()
                .map(|k| ValidatorInfo {
                    address: k.public_key().derive_address(),
                    voting_power: 1,
                    active: true,
                })
                .collect(),
        )
        .unwrap();

        let valid_future_vote = sign_vote(&chain_id, &keys[0], 10, 2, 0xaa);
        let mut forged_future_vote = sign_vote(&chain_id, &keys[1], 10, 2, 0xbb);
        forged_future_vote.vote.block_hash = Hash256::from_bytes([0xcc; 32]);

        let expected_server_peer = derive_peer_id(&kp_b.public);
        let expected_client_peer = derive_peer_id(&kp_a.public);

        let v_clone = valid_future_vote.clone();
        let f_clone = forged_future_vote.clone();
        let server_task = tokio::spawn(async move {
            let mut conn = listener.accept().await.unwrap();
            assert_eq!(conn.peer_id(), &expected_server_peer);
            let mut limiter = PeerRateLimiter::new(RateLimitPolicy {
                max_messages_per_sec: 2,
                max_payload_bytes: 1024 * 1024,
                max_inbound_peers: 8,
            });
            let mut future_buf = FutureMessageBuffer::new(2, 4, 16, 4);

            // 1. Valid future vote verified and buffered
            let m1 = conn.recv_message(Some(&mut limiter)).await.unwrap();
            if let NetworkMessage::ConsensusVote(v) = m1 {
                assert!(future_buf.push(&chain_id, &model, 10, 0, v).is_ok());
            } else {
                panic!("expected ConsensusVote");
            }
            assert_eq!(future_buf.len(), 1);

            // 2. Exact replay MUST be rejected by ReplayCache
            assert_eq!(
                conn.recv_message(Some(&mut limiter)).await,
                Err(NetworkError::ReplayDetected)
            );

            // 3. Third message in same second hits rate limiter flood cap
            let r3 = conn.recv_message(Some(&mut limiter)).await;
            assert!(matches!(r3, Err(NetworkError::RateLimited)));

            // Check forged vote sent on fresh limiter window is rejected before buffer entry
            let mut fresh_limiter = PeerRateLimiter::new(RateLimitPolicy::default());
            let m4 = conn.recv_message(Some(&mut fresh_limiter)).await.unwrap();
            if let NetworkMessage::ConsensusVote(v) = m4 {
                assert_eq!(
                    future_buf.push(&chain_id, &model, 10, 0, v),
                    Err(NetworkError::InvalidConsensusMessage)
                );
            } else {
                panic!("expected forged ConsensusVote");
            }
            assert_eq!(future_buf.len(), 1);
            let drained = future_buf.drain_ready(10, 2);
            assert_eq!(drained, vec![v_clone]);
            assert!(future_buf.is_empty());
        });

        let mut client = dial_noise_tcp(addr, &kp_b.private, cfg_client)
            .await
            .unwrap();
        assert_eq!(client.peer_id(), &expected_client_peer);

        client
            .send_message(&NetworkMessage::ConsensusVote(valid_future_vote.clone()))
            .await
            .unwrap();
        // Replay exact same vote
        client
            .send_message(&NetworkMessage::ConsensusVote(valid_future_vote))
            .await
            .unwrap();
        // Flood message triggering rate limit
        client.send_message(&NetworkMessage::Ping(1)).await.unwrap();
        // Forged future vote (still transported encrypted; rejected at verification boundary)
        client
            .send_message(&NetworkMessage::ConsensusVote(f_clone))
            .await
            .unwrap();

        server_task.await.unwrap();
    }

    #[tokio::test]
    async fn noise_tcp_rejects_chain_id_mismatch_and_supports_reconnect() {
        let chain_a = test_chain_id();
        let chain_b = ChainId::new("kyrax-wrong-chain").unwrap();
        let kp_srv = generate_noise_static_keypair().unwrap();
        let kp_cli = generate_noise_static_keypair().unwrap();

        let listener = NoiseTcpListener::bind(
            "127.0.0.1:0",
            kp_srv.private.clone(),
            TransportConfig::devnet_default(chain_a.clone()),
        )
        .await
        .unwrap();
        let addr = listener.local_addr().unwrap();

        let srv_task = tokio::spawn(async move {
            // First inbound attempt: wrong chain_id -> must reject
            assert_eq!(
                listener.accept().await.err(),
                Some(NetworkError::ChainIdMismatch)
            );
            // Second inbound attempt (reconnect with valid chain_id) -> must succeed
            let mut conn = listener.accept().await.unwrap();
            let msg = conn.recv_message(None).await.unwrap();
            assert_eq!(msg, NetworkMessage::Ping(77));
            conn.send_message(&NetworkMessage::Pong(77)).await.unwrap();
        });

        let bad_dial = dial_noise_tcp(
            addr,
            &kp_cli.private,
            TransportConfig::devnet_default(chain_b),
        )
        .await;
        assert_eq!(bad_dial.err(), Some(NetworkError::ChainIdMismatch));

        // Reconnect with matching chain_id
        let mut good = dial_noise_tcp(
            addr,
            &kp_cli.private,
            TransportConfig::devnet_default(chain_a),
        )
        .await
        .unwrap();
        good.send_message(&NetworkMessage::Ping(77)).await.unwrap();
        assert_eq!(
            good.recv_message(None).await.unwrap(),
            NetworkMessage::Pong(77)
        );

        srv_task.await.unwrap();
    }

    #[tokio::test]
    async fn noise_tcp_rejects_old_protocol_version_v1() {
        let chain_id = test_chain_id();
        let kp_srv = generate_noise_static_keypair().unwrap();
        let kp_cli = generate_noise_static_keypair().unwrap();

        let listener = NoiseTcpListener::bind(
            "127.0.0.1:0",
            kp_srv.private.clone(),
            TransportConfig::devnet_default(chain_id.clone()),
        )
        .await
        .unwrap();
        let addr = listener.local_addr().unwrap();

        let srv_task = tokio::spawn(async move {
            assert_eq!(
                listener.accept().await.err(),
                Some(NetworkError::ProtocolVersionMismatch)
            );
        });

        let mut stream = TcpStream::connect(addr).await.unwrap();
        let params: NoiseParams = NOISE_PATTERN.parse().unwrap();
        let mut hs = Builder::new(params)
            .local_private_key(&kp_cli.private)
            .build_initiator()
            .unwrap();
        let mut buf = vec![0u8; NOISE_MAX_WIRE_FRAME];
        let io_timeout = Duration::from_secs(5);

        let len1 = hs.write_message(&[], &mut buf).unwrap();
        write_raw_frame(&mut stream, &buf[..len1], NOISE_MAX_WIRE_FRAME, io_timeout)
            .await
            .unwrap();
        let m2 = read_raw_frame(&mut stream, NOISE_MAX_WIRE_FRAME, io_timeout)
            .await
            .unwrap();
        hs.read_message(&m2, &mut buf).unwrap();
        let len3 = hs.write_message(&[], &mut buf).unwrap();
        write_raw_frame(&mut stream, &buf[..len3], NOISE_MAX_WIRE_FRAME, io_timeout)
            .await
            .unwrap();

        let mut noise = hs.into_transport_mode().unwrap();
        let old_hs = NetworkMessage::Handshake {
            protocol_version: 1,
            chain_id,
            best_height: 0,
        };
        let payload = serialize_message(&old_hs, 1024 * 1024).unwrap();
        let total_len = (payload.len() as u32).to_be_bytes();
        let mut cipher = vec![0u8; payload.len() + 64];
        let w_len = noise.write_message(&total_len, &mut cipher).unwrap();
        write_raw_frame(
            &mut stream,
            &cipher[..w_len],
            NOISE_MAX_WIRE_FRAME,
            io_timeout,
        )
        .await
        .unwrap();
        let w_body = noise.write_message(&payload, &mut cipher).unwrap();
        write_raw_frame(
            &mut stream,
            &cipher[..w_body],
            NOISE_MAX_WIRE_FRAME,
            io_timeout,
        )
        .await
        .unwrap();

        srv_task.await.unwrap();
    }

    #[tokio::test]
    async fn stalled_tcp_client_does_not_block_concurrent_handshake() {
        let chain_id = test_chain_id();
        let kp_srv = generate_noise_static_keypair().unwrap();
        let kp_cli = generate_noise_static_keypair().unwrap();
        let mut cfg = TransportConfig::devnet_default(chain_id.clone());
        cfg.io_timeout = Duration::from_secs(3);

        let listener = Arc::new(
            NoiseTcpListener::bind("127.0.0.1:0", kp_srv.private.clone(), cfg)
                .await
                .unwrap(),
        );
        let addr = listener.local_addr().unwrap();

        // Keep an idle raw TCP socket open to simulate a stalled slow client.
        let _stalled = TcpStream::connect(addr).await.unwrap();
        let (s1, a1) = listener.accept_raw().await.unwrap();
        let l1 = Arc::clone(&listener);
        let stalled_task = tokio::spawn(async move { l1.complete_handshake(s1, a1).await });

        let l2 = Arc::clone(&listener);
        let fast_srv = tokio::spawn(async move {
            let (s2, a2) = l2.accept_raw().await.unwrap();
            l2.complete_handshake(s2, a2).await
        });

        let dial_cfg = TransportConfig::devnet_default(chain_id);

        let client = timeout(
            Duration::from_secs(1),
            dial_noise_tcp(addr, &kp_cli.private, dial_cfg),
        )
        .await
        .expect("honest handshake must not wait behind stalled TCP client")
        .unwrap();
        let server_conn = fast_srv.await.unwrap().unwrap();
        assert_eq!(server_conn.peer_id(), &derive_peer_id(&kp_cli.public));
        assert_eq!(client.peer_id(), &derive_peer_id(&kp_srv.public));

        stalled_task.abort();
    }
}
