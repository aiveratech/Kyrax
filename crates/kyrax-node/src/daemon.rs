//! # kyrax-node::daemon
//!
//! Real multi-process KYRAX node runtime wiring:
//! - Persistent `0o600` Curve25519 Noise static identity (`p2p_static.key`)
//! - Real `NoiseTcpListener` + `dial_noise_tcp` (`Noise_XX_25519_ChaChaPoly_SHA256`)
//! - Peer discovery (`PeerAnnounce` / `PeerList`) and automatic reconnect
//! - `PeerRateLimiter`, `ReplayCache`, and `FutureMessageBuffer` enforcement
//! - `HeightConsensusState` (`Prepare -> PreCommit -> Commit`), `RoundTimeoutDriver`,
//!   write-before-sign `SigningWatermark`, and `Commit` QC catch-up sync
//! - Live read-only JSON RPC (`/status`, `/block/:height`, `/metrics`) and Prometheus `/metrics`
//!
//! NOTE: Local devnet research prototype (`RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`).

use crate::block_executor::{
    build_candidate_block, validate_and_execute_block, BlockBuildParams, ExecutedBlock,
};
use crate::mempool::{MempoolConfig, TransactionPool, DEFAULT_MAX_TX_BYTES};
use crate::state_store::block_state_batch_ops;
use crate::{
    bootstrap_node, GenesisConfig, GenesisValidator, NodeConfig, NodeError, NodeMetrics,
    DEFAULT_VALIDATOR_KEY_FILE,
};
use bincode::Options;
use kyrax_consensus::{
    HeightConsensusState, QuorumCertificate, QuorumModel, RoundTimeoutDriver, SignedConsensusVote,
    SignedNewView, SignedProposal, SignedViewChange, VotePhase, CONSENSUS_MATURITY_STATUS,
};
use kyrax_cryptography::sha256_domain;
use kyrax_execution::DeterministicState;
use kyrax_network::{
    derive_peer_id, dial_noise_tcp, generate_noise_static_keypair, FutureMessageBuffer,
    NetworkError, NetworkMessage, NoiseTcpConnection, NoiseTcpListener, PeerId, PeerRateLimiter,
    RateLimitPolicy, TransportConfig,
};
use kyrax_storage::{
    AtomicFileStorage, BatchOp, StorageBackend, StorageNamespace, CONSENSUS_HEADER_META_KEY,
    CONSENSUS_HEIGHT_STATE_KEY, GENESIS_IDENTITY_KEY, VALIDATOR_WATERMARK_KEY,
};
use kyrax_types::{Address, BlockHeight, ChainId, Hash256, Round};
use kyrax_validator::{SigningWatermark, ValidatorError, ValidatorNode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, Mutex as AsyncMutex, Semaphore};
use tracing::{debug, info, warn};

#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

pub const DEFAULT_P2P_KEY_FILE: &str = "p2p_static.key";
const P2P_KEY_MAGIC: &[u8; 8] = b"KYXP2P01";
const P2P_KEY_RAW_LEN: usize = 64; // 32-byte private || 32-byte public
const P2P_KEY_TOTAL_LEN: usize = P2P_KEY_MAGIC.len() + 32 + P2P_KEY_RAW_LEN;
const MAX_KNOWN_PEER_ADDRS: usize = 256;
const MAX_VIEW_CHANGE_SLOTS: usize = 64;
const MAX_ACTIVE_PROPOSALS: usize = 128;
const MAX_FUTURE_HEADERS: usize = 128;
const MAX_FUTURE_ROUND_LOOKAHEAD: Round = 16;
const MAX_HEADER_META_BYTES: u64 = 4 * 1024 * 1024;
const MAX_FINALIZED_BLOCK_BYTES: u64 = 4 * 1024 * 1024;
const MAX_CONCURRENT_HANDSHAKES: usize = 16;
const MAX_CONCURRENT_RPC_CONNS: usize = 64;
const MAX_RPC_BLOCKS_RETURNED: usize = 128;
const MAX_HTTP_REQUESTS_PER_SEC: u32 = 60;
const MAX_TRACKED_HTTP_IPS: usize = 256;
const MAX_RPC_TX_BODY_BYTES: usize = 64 * 1024;
const MAX_P2P_BLOCK_BODY_BYTES: usize = 2 * 1024 * 1024;
const MAX_HTTP_HEADER_BYTES: usize = 8 * 1024;
const MAX_INBOUND_EVENT_QUEUE: usize = 1024;
const RATE_LIMIT_PRUNE_INTERVAL_MS: u64 = 1_000;
const RATE_LIMIT_WINDOW_TTL_SEC: u64 = 60;

struct HttpRateLimiter {
    windows: BTreeMap<IpAddr, (u64, u32)>,
}

impl HttpRateLimiter {
    fn new() -> Self {
        Self {
            windows: BTreeMap::new(),
        }
    }

    fn allow(&mut self, ip: IpAddr, now_sec: u64) -> bool {
        let cutoff = now_sec.saturating_sub(RATE_LIMIT_WINDOW_TTL_SEC);
        self.windows.retain(|_, (sec, _)| *sec >= cutoff);
        if !self.windows.contains_key(&ip) && self.windows.len() >= MAX_TRACKED_HTTP_IPS {
            return false;
        }
        let entry = self.windows.entry(ip).or_insert((now_sec, 0));
        if entry.0 != now_sec {
            *entry = (now_sec, 0);
        }
        if entry.1 >= MAX_HTTP_REQUESTS_PER_SEC {
            return false;
        }
        entry.1 += 1;
        true
    }
}

fn parse_blocks_pagination(query: Option<&str>) -> (usize, usize) {
    let mut limit = MAX_RPC_BLOCKS_RETURNED;
    let mut offset = 0usize;
    if let Some(q) = query {
        for pair in q.split('&') {
            if let Some(v) = pair.strip_prefix("limit=") {
                if let Ok(parsed) = v.parse::<usize>() {
                    limit = parsed.clamp(1, MAX_RPC_BLOCKS_RETURNED);
                }
            } else if let Some(v) = pair.strip_prefix("offset=") {
                if let Ok(parsed) = v.parse::<usize>() {
                    offset = parsed;
                }
            }
        }
    }
    (limit, offset)
}

fn prune_rate_limiter_windows(limiter: &StdMutex<PeerRateLimiter>, now_sec: u64) {
    if let Ok(mut guard) = limiter.lock() {
        guard.prune_older_than(now_sec.saturating_sub(RATE_LIMIT_WINDOW_TTL_SEC));
    }
}

fn effective_p2p_advertise_addr(config: &NodeConfig, listen_addr: SocketAddr) -> Option<String> {
    if let Some(adv) = &config.p2p_advertise_addr {
        let trimmed = adv.trim();
        if crate::is_valid_peer_addr(trimmed) {
            return Some(trimmed.to_string());
        }
        return None;
    }
    if listen_addr.ip().is_unspecified() {
        None
    } else {
        Some(listen_addr.to_string())
    }
}

/// Non-secret node identity summary printed by `--init-keys-only`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct NodeIdentitySummary {
    pub node_id: String,
    pub chain_id: String,
    pub validator_address: String,
    pub peer_id: String,
    pub consensus_status: String,
}

/// Verified canonical origin header metadata bound to a candidate `block_hash`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct VerifiedBlockHeader {
    pub height: BlockHeight,
    pub prev_block_hash: Hash256,
    pub header_round: Round,
    pub header_proposer: Address,
    pub block_hash: Hash256,
}

/// Persisted finalized block proof stored in `AtomicFileStorage`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FinalizedBlockRecord {
    pub height: BlockHeight,
    pub prev_block_hash: Hash256,
    pub round: Round,
    pub header_round: Round,
    pub proposer: Address,
    pub block_hash: Hash256,
    pub commit_qc: QuorumCertificate,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RpcBlockSummary {
    pub height: BlockHeight,
    pub block_hash: String,
    #[serde(default)]
    pub prev_block_hash: String,
    #[serde(default)]
    pub round: Round,
    #[serde(default)]
    pub header_round: Round,
    #[serde(default)]
    pub header_proposer: String,
    pub voter_count: usize,
    pub voters: Vec<String>,
    pub commit_qc: QuorumCertificate,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RpcHealthResponse {
    pub status: String,
    pub node_id: String,
    pub chain_id: String,
    pub consensus_status: String,
    pub is_live_network: bool,
    pub data_source: String,
    pub current_height: BlockHeight,
    pub finalized_height: BlockHeight,
    pub connected_peers: usize,
    #[serde(default)]
    pub halted: bool,
    #[serde(default)]
    pub halted_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RpcValidatorEntry {
    pub id: String,
    pub address: String,
    pub voting_power: u64,
    pub active: bool,
    pub is_self: bool,
    pub consensus_status: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RpcPeerEntry {
    pub peer_id: String,
    pub listen_addr: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RpcPeersResponse {
    pub node_id: String,
    pub peer_id: String,
    pub p2p_listen_addr: String,
    pub connected_peers: usize,
    pub peers: Vec<RpcPeerEntry>,
    pub known_peer_addrs: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RpcWatermarkSummary {
    pub last_height: BlockHeight,
    pub last_round: Round,
    pub last_phase: Option<VotePhase>,
    pub last_signed_hash: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NodeRpcStatus {
    pub node_id: String,
    pub network: String,
    pub chain_id: String,
    pub consensus_status: String,
    pub is_live_network: bool,
    pub validator_address: String,
    pub peer_id: String,
    pub p2p_listen_addr: String,
    pub rpc_listen_addr: String,
    pub current_height: BlockHeight,
    pub current_round: Round,
    pub finalized_height: BlockHeight,
    pub latest_finalized_hash: Option<String>,
    pub finalized_blocks: Vec<RpcBlockSummary>,
    pub connected_peers: usize,
    pub connected_peer_ids: Vec<String>,
    pub known_peer_addrs: Vec<String>,
    pub watermark: RpcWatermarkSummary,
    pub view_changes: u64,
    pub buffered_future_votes: usize,
    pub rejected_stale_messages: u64,
    pub rejected_invalid_messages: u64,
    pub latest_signed_vote: Option<SignedConsensusVote>,
    #[serde(default)]
    pub halted: bool,
    #[serde(default)]
    pub halted_reason: Option<String>,
    #[serde(default)]
    pub target_block_time_ms: Option<u64>,
    #[serde(default)]
    pub genesis_hash: Option<String>,
}

/// Persistent Curve25519 Noise static keypair stored with `0o600` permissions and SHA-256 checksum.
#[derive(Clone)]
pub struct P2pStaticIdentity {
    pub private: Vec<u8>,
    pub public: Vec<u8>,
    pub peer_id: PeerId,
}

impl std::fmt::Debug for P2pStaticIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("P2pStaticIdentity")
            .field("private", &"[REDACTED]")
            .field("public_len", &self.public.len())
            .field("peer_id", &self.peer_id)
            .finish()
    }
}

pub fn load_or_create_p2p_identity(path: &Path) -> Result<P2pStaticIdentity, NodeError> {
    if path.exists() {
        verify_p2p_key_permissions(path)?;
        let mut raw = Vec::new();
        File::open(path)
            .map_err(|e| NodeError::RuntimeError(e.to_string()))?
            .take(P2P_KEY_TOTAL_LEN as u64 + 1)
            .read_to_end(&mut raw)
            .map_err(|e| NodeError::RuntimeError(e.to_string()))?;
        if raw.len() != P2P_KEY_TOTAL_LEN || &raw[..P2P_KEY_MAGIC.len()] != P2P_KEY_MAGIC {
            return Err(NodeError::RuntimeError(
                "p2p_static.key failed magic or length validation".into(),
            ));
        }
        let checksum_start = P2P_KEY_MAGIC.len();
        let body_start = checksum_start + 32;
        let stored_checksum = &raw[checksum_start..body_start];
        let body = &raw[body_start..];
        if Sha256::digest(body).as_slice() != stored_checksum {
            return Err(NodeError::RuntimeError(
                "p2p_static.key failed SHA-256 checksum".into(),
            ));
        }
        let private = body[..32].to_vec();
        let public = body[32..64].to_vec();
        let peer_id = derive_peer_id(&public);
        Ok(P2pStaticIdentity {
            private,
            public,
            peer_id,
        })
    } else {
        let kp =
            generate_noise_static_keypair().map_err(|e| NodeError::RuntimeError(e.to_string()))?;
        if kp.private.len() != 32 || kp.public.len() != 32 {
            return Err(NodeError::RuntimeError(
                "unexpected Noise Curve25519 key length".into(),
            ));
        }
        let mut body = Vec::with_capacity(P2P_KEY_RAW_LEN);
        body.extend_from_slice(&kp.private);
        body.extend_from_slice(&kp.public);
        write_p2p_key_atomic(path, &body)?;
        let peer_id = derive_peer_id(&kp.public);
        Ok(P2pStaticIdentity {
            private: kp.private,
            public: kp.public,
            peer_id,
        })
    }
}

fn verify_p2p_key_permissions(path: &Path) -> Result<(), NodeError> {
    #[cfg(unix)]
    {
        let meta =
            fs::symlink_metadata(path).map_err(|e| NodeError::RuntimeError(e.to_string()))?;
        if meta.file_type().is_symlink() {
            return Err(NodeError::RuntimeError(
                "p2p_static.key path must not be a symlink".into(),
            ));
        }
        let mode = meta.permissions().mode() & 0o777;
        if mode != 0o600 {
            return Err(NodeError::RuntimeError(format!(
                "insecure p2p_static.key permissions ({mode:#o}); expected 0o600"
            )));
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

fn write_p2p_key_atomic(path: &Path, body: &[u8]) -> Result<(), NodeError> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| NodeError::RuntimeError(e.to_string()))?;

    let tmp_name = format!(
        ".{}.tmp.{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("p2p_static"),
        std::process::id()
    );
    let tmp_path = parent.join(tmp_name);
    let checksum = Sha256::digest(body);

    let write_result = (|| -> Result<(), NodeError> {
        let mut opts = OpenOptions::new();
        opts.create(true).write(true).truncate(true);
        #[cfg(unix)]
        opts.mode(0o600);

        let mut file = opts
            .open(&tmp_path)
            .map_err(|e| NodeError::RuntimeError(e.to_string()))?;
        #[cfg(unix)]
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|e| NodeError::RuntimeError(e.to_string()))?;

        file.write_all(P2P_KEY_MAGIC)
            .map_err(|e| NodeError::RuntimeError(e.to_string()))?;
        file.write_all(&checksum)
            .map_err(|e| NodeError::RuntimeError(e.to_string()))?;
        file.write_all(body)
            .map_err(|e| NodeError::RuntimeError(e.to_string()))?;
        file.sync_all()
            .map_err(|e| NodeError::RuntimeError(e.to_string()))?;
        drop(file);

        fs::rename(&tmp_path, path).map_err(|e| NodeError::RuntimeError(e.to_string()))?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    let dir = File::open(parent).map_err(|e| NodeError::RuntimeError(e.to_string()))?;
    dir.sync_all()
        .map_err(|e| NodeError::RuntimeError(e.to_string()))?;
    Ok(())
}

/// Initializes persistent validator & P2P key files (without starting sockets) and returns
/// non-secret public identity metadata.
pub fn init_node_identity(config: &NodeConfig) -> Result<NodeIdentitySummary, NodeError> {
    let (_store, validator) = bootstrap_node(config, None)?;
    let data_dir = config.data_dir.as_ref().ok_or(NodeError::MissingDataDir)?;
    let p2p_key_path = data_dir.join(DEFAULT_P2P_KEY_FILE);
    let p2p_id = load_or_create_p2p_identity(&p2p_key_path)?;
    Ok(NodeIdentitySummary {
        node_id: config.node_id.clone(),
        chain_id: config.chain_id.as_str().to_string(),
        validator_address: validator.address().to_string(),
        peer_id: p2p_id.peer_id.0,
        consensus_status: CONSENSUS_MATURITY_STATUS.to_string(),
    })
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn block_storage_key(height: BlockHeight) -> Vec<u8> {
    format!("block:{height}").into_bytes()
}

fn block_summary(rec: &FinalizedBlockRecord) -> RpcBlockSummary {
    RpcBlockSummary {
        height: rec.height,
        block_hash: rec.block_hash.to_string(),
        prev_block_hash: rec.prev_block_hash.to_string(),
        round: rec.round,
        header_round: rec.header_round,
        header_proposer: rec.proposer.to_string(),
        voter_count: rec.commit_qc.votes.len(),
        voters: rec
            .commit_qc
            .votes
            .iter()
            .map(|v| v.vote.voter.to_string())
            .collect(),
        commit_qc: rec.commit_qc.clone(),
    }
}

fn serialize_verified_headers(
    height: BlockHeight,
    headers: &BTreeMap<(BlockHeight, Hash256), VerifiedBlockHeader>,
) -> Result<Vec<u8>, NodeError> {
    let entries: BTreeMap<Hash256, VerifiedBlockHeader> = headers
        .iter()
        .filter(|((h, _), _)| *h == height)
        .map(|((_, hash), header)| (*hash, header.clone()))
        .collect();
    bincode::serialize(&entries).map_err(|e| NodeError::StorageError(e.to_string()))
}

/// Pins a node's durable store to exactly one canonical genesis identity.
pub(crate) fn ensure_genesis_identity(
    store: &mut AtomicFileStorage,
    genesis_hash: Option<&str>,
) -> Result<(), NodeError> {
    let stored = store
        .get(StorageNamespace::Metadata, GENESIS_IDENTITY_KEY)
        .map_err(|e| NodeError::StorageError(e.to_string()))?;

    match (genesis_hash, stored) {
        (Some(expected), Some(bytes)) => {
            let actual = std::str::from_utf8(&bytes).map_err(|_| {
                NodeError::StorageError("stored genesis identity is not valid UTF-8".into())
            })?;
            if actual != expected {
                return Err(NodeError::InvalidGenesis(
                    "genesis identity does not match the identity pinned in persistent storage"
                        .into(),
                ));
            }
            Ok(())
        }
        (Some(expected), None) => {
            if !store.is_empty() {
                return Err(NodeError::InvalidGenesis(
                    "persistent storage has records but no genesis identity; refusing implicit migration"
                        .into(),
                ));
            }
            store
                .apply_batch(vec![BatchOp::Put {
                    namespace: StorageNamespace::Metadata,
                    key: GENESIS_IDENTITY_KEY.to_vec(),
                    value: expected.as_bytes().to_vec(),
                }])
                .map_err(|e| NodeError::StorageError(e.to_string()))
        }
        (None, Some(_)) => Err(NodeError::InvalidGenesis(
            "persistent storage is pinned to a genesis, but no genesis file is configured".into(),
        )),
        (None, None) => Ok(()),
    }
}

fn save_height_state_and_headers(
    store: &mut dyn StorageBackend,
    state: &HeightConsensusState,
    headers: &BTreeMap<(BlockHeight, Hash256), VerifiedBlockHeader>,
) -> Result<(), NodeError> {
    let state_bytes = state
        .to_bytes()
        .map_err(|e| NodeError::StorageError(e.to_string()))?;
    let header_bytes = serialize_verified_headers(state.height, headers)?;
    store
        .apply_batch(vec![
            BatchOp::Put {
                namespace: StorageNamespace::ValidatorState,
                key: CONSENSUS_HEIGHT_STATE_KEY.to_vec(),
                value: state_bytes,
            },
            BatchOp::Put {
                namespace: StorageNamespace::ValidatorState,
                key: CONSENSUS_HEADER_META_KEY.to_vec(),
                value: header_bytes,
            },
        ])
        .map_err(|e| NodeError::StorageError(e.to_string()))
}

fn load_verified_headers(
    store: &dyn StorageBackend,
    next_height: BlockHeight,
    prev_finalized_hash: Hash256,
    current_round: Round,
    locked_hash: Option<Hash256>,
    chain_id: &ChainId,
    model: Option<&QuorumModel>,
) -> Result<BTreeMap<(BlockHeight, Hash256), VerifiedBlockHeader>, NodeError> {
    let raw = store
        .get(StorageNamespace::ValidatorState, CONSENSUS_HEADER_META_KEY)
        .map_err(|e| NodeError::StorageError(e.to_string()))?;
    let Some(bytes) = raw else {
        if locked_hash.is_some() {
            return Err(NodeError::ValidatorInitError(format!(
                "missing persisted header metadata for locked block at height {next_height}"
            )));
        }
        return Ok(BTreeMap::new());
    };
    let entries: BTreeMap<Hash256, VerifiedBlockHeader> = bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(MAX_HEADER_META_BYTES)
        .deserialize(&bytes)
        .map_err(|e| NodeError::ValidatorInitError(e.to_string()))?;
    if entries.is_empty() {
        if locked_hash.is_some() {
            return Err(NodeError::ValidatorInitError(format!(
                "empty persisted header metadata for locked block at height {next_height}"
            )));
        }
        return Ok(BTreeMap::new());
    }
    let model = model.ok_or_else(|| {
        NodeError::ValidatorInitError(
            "cannot validate persisted header metadata without a validator model".into(),
        )
    })?;
    let mut verified = BTreeMap::new();
    for (hash, header) in entries {
        if header.block_hash != hash
            || !verify_canonical_header(
                chain_id,
                model,
                next_height,
                current_round,
                Some(prev_finalized_hash),
                &header,
            )
        {
            return Err(NodeError::ValidatorInitError(format!(
                "persisted header metadata failed canonical validation at height {next_height}"
            )));
        }
        verified.insert((next_height, hash), header);
    }
    if let Some(locked) = locked_hash {
        if !verified.contains_key(&(next_height, locked)) {
            return Err(NodeError::ValidatorInitError(format!(
                "persisted header metadata missing locked hash at height {next_height}"
            )));
        }
    }
    Ok(verified)
}

fn verify_canonical_header(
    chain_id: &ChainId,
    model: &QuorumModel,
    height: BlockHeight,
    max_round: Round,
    expected_prev_hash: Option<Hash256>,
    header: &VerifiedBlockHeader,
) -> bool {
    if header.height != height || header.header_round > max_round {
        return false;
    }
    if let Some(expected_prev) = expected_prev_hash {
        if header.prev_block_hash != expected_prev {
            return false;
        }
    }
    let Ok(expected_proposer) = model.select_proposer_round_robin(height, header.header_round)
    else {
        return false;
    };
    if header.header_proposer != expected_proposer {
        return false;
    }
    derive_candidate_block_hash(
        chain_id,
        header.height,
        header.header_round,
        header.header_proposer,
        header.prev_block_hash,
    ) == header.block_hash
}

#[cfg(test)]
fn save_finalized_block_with_watermark(
    store: &mut dyn StorageBackend,
    record: &FinalizedBlockRecord,
    next_height_state: &HeightConsensusState,
    watermark: Option<&SigningWatermark>,
) -> Result<(), NodeError> {
    save_finalized_block_with_execution(store, record, next_height_state, watermark, None)
}

fn save_finalized_block_with_execution(
    store: &mut dyn StorageBackend,
    record: &FinalizedBlockRecord,
    next_height_state: &HeightConsensusState,
    watermark: Option<&SigningWatermark>,
    executed: Option<&ExecutedBlock>,
) -> Result<(), NodeError> {
    let encoded = bincode::serialize(record).map_err(|e| NodeError::StorageError(e.to_string()))?;
    let next_height_bytes = next_height_state
        .to_bytes()
        .map_err(|e| NodeError::StorageError(e.to_string()))?;
    let mut ops = vec![
        BatchOp::Put {
            namespace: StorageNamespace::Blocks,
            key: block_storage_key(record.height),
            value: encoded,
        },
        BatchOp::Put {
            namespace: StorageNamespace::Metadata,
            key: kyrax_storage::LATEST_HEIGHT_KEY.to_vec(),
            value: record.height.to_le_bytes().to_vec(),
        },
        BatchOp::Put {
            namespace: StorageNamespace::Metadata,
            key: kyrax_storage::LATEST_STATE_ROOT_KEY.to_vec(),
            value: record.block_hash.as_bytes().to_vec(),
        },
        BatchOp::Put {
            namespace: StorageNamespace::ValidatorState,
            key: CONSENSUS_HEIGHT_STATE_KEY.to_vec(),
            value: next_height_bytes,
        },
        BatchOp::Delete {
            namespace: StorageNamespace::ValidatorState,
            key: CONSENSUS_HEADER_META_KEY.to_vec(),
        },
    ];
    if let Some(wm) = watermark {
        let wm_bytes =
            bincode::serialize(wm).map_err(|e| NodeError::StorageError(e.to_string()))?;
        ops.push(BatchOp::Put {
            namespace: StorageNamespace::ValidatorState,
            key: VALIDATOR_WATERMARK_KEY.to_vec(),
            value: wm_bytes,
        });
    }
    if let Some(exec) = executed {
        let exec_ops = block_state_batch_ops(&exec.block, &exec.next_state)
            .map_err(|e| NodeError::StorageError(e.to_string()))?;
        for op in exec_ops {
            let is_shared_meta = matches!(
                &op,
                BatchOp::Put {
                    namespace: StorageNamespace::Metadata,
                    key,
                    ..
                } if key.as_slice() == kyrax_storage::LATEST_HEIGHT_KEY
                    || key.as_slice() == kyrax_storage::LATEST_STATE_ROOT_KEY
            );
            if !is_shared_meta {
                ops.push(op);
            }
        }
    }
    store
        .apply_batch(ops)
        .map_err(|e| NodeError::StorageError(e.to_string()))
}

fn load_finalized_blocks(
    store: &dyn StorageBackend,
    max_height: BlockHeight,
    chain_id: &ChainId,
    model: Option<&QuorumModel>,
) -> Result<BTreeMap<BlockHeight, FinalizedBlockRecord>, NodeError> {
    if max_height == 0 {
        return Ok(BTreeMap::new());
    }

    let model = model.ok_or_else(|| {
        NodeError::StorageError(
            "cannot validate persisted finalized blocks without a validator model".into(),
        )
    })?;
    let mut map = BTreeMap::new();
    let mut expected_prev_hash = Hash256::ZERO;
    for h in 1..=max_height {
        let bytes = store
            .get(StorageNamespace::Blocks, &block_storage_key(h))
            .map_err(|e| NodeError::StorageError(e.to_string()))?
            .ok_or_else(|| {
                NodeError::StorageError(format!("missing finalized block record at height {h}"))
            })?;
        let record: FinalizedBlockRecord = bincode::DefaultOptions::new()
            .with_fixint_encoding()
            .with_limit(MAX_FINALIZED_BLOCK_BYTES)
            .deserialize(&bytes)
            .map_err(|e| NodeError::StorageError(e.to_string()))?;
        let expected_proposer = model
            .select_proposer_round_robin(h, record.header_round)
            .map_err(|e| {
                NodeError::StorageError(format!(
                    "cannot derive proposer for finalized block at height {h}: {e}"
                ))
            })?;
        if record.height != h
            || record.prev_block_hash != expected_prev_hash
            || record.header_round > record.round
            || record.proposer != expected_proposer
            || record.commit_qc.chain_id != *chain_id
            || record.commit_qc.height != h
            || record.commit_qc.round != record.round
            || record.commit_qc.phase != VotePhase::Commit
            || record.commit_qc.block_hash != record.block_hash
            || derive_candidate_block_hash(
                chain_id,
                record.height,
                record.header_round,
                record.proposer,
                record.prev_block_hash,
            ) != record.block_hash
        {
            return Err(NodeError::StorageError(format!(
                "inconsistent finalized block record at height {h}"
            )));
        }
        record.commit_qc.verify(chain_id, model).map_err(|e| {
            NodeError::StorageError(format!("invalid finalized block QC at height {h}: {e}"))
        })?;
        expected_prev_hash = record.block_hash;
        map.insert(h, record);
    }
    let root_bytes = store
        .get(
            StorageNamespace::Metadata,
            kyrax_storage::LATEST_STATE_ROOT_KEY,
        )
        .map_err(|e| NodeError::StorageError(e.to_string()))?
        .ok_or_else(|| {
            NodeError::StorageError(format!(
                "missing latest_state_root at finalized height {max_height}"
            ))
        })?;
    if root_bytes.as_slice() != expected_prev_hash.as_bytes() {
        return Err(NodeError::StorageError(format!(
            "latest_state_root mismatch at finalized height {max_height}"
        )));
    }
    Ok(map)
}

fn derive_candidate_block_hash(
    chain_id: &ChainId,
    height: BlockHeight,
    round: Round,
    proposer: Address,
    prev_hash: Hash256,
) -> Hash256 {
    let mut payload = Vec::new();
    payload.extend_from_slice(chain_id.as_str().as_bytes());
    payload.extend_from_slice(&height.to_le_bytes());
    payload.extend_from_slice(&round.to_le_bytes());
    payload.extend_from_slice(proposer.as_bytes());
    payload.extend_from_slice(prev_hash.as_bytes());
    sha256_domain(b"KYRAX_DEVNET_BLOCK_CANDIDATE_V1", &payload)
}

struct PeerHandle {
    conn_id: u64,
    tx: mpsc::Sender<NetworkMessage>,
}

enum InboundEvent {
    PeerConnected {
        peer_id: PeerId,
        conn_id: u64,
        is_inbound: bool,
        writer_tx: mpsc::Sender<NetworkMessage>,
    },
    PeerDisconnected {
        peer_id: PeerId,
        conn_id: u64,
    },
    Message {
        from_peer: PeerId,
        msg: Box<NetworkMessage>,
    },
    RejectedInbound {
        is_stale: bool,
    },
}

struct NodeRuntime {
    config: NodeConfig,
    mempool: TransactionPool,
    exec_state: DeterministicState,
    verified_block_bodies: BTreeMap<(BlockHeight, Hash256), ExecutedBlock>,
    p2p_identity: P2pStaticIdentity,
    p2p_listen_addr: SocketAddr,
    rpc_listen_addr: SocketAddr,
    store: AtomicFileStorage,
    validator: ValidatorNode,
    model: Option<QuorumModel>,
    genesis_validators: Vec<GenesisValidator>,
    genesis_target_block_time_ms: Option<u64>,
    genesis_hash: Option<String>,
    hstate: HeightConsensusState,
    finalized_height: BlockHeight,
    finalized_blocks: BTreeMap<BlockHeight, FinalizedBlockRecord>,
    last_finalized_at_ms: u64,
    timeout_driver: RoundTimeoutDriver,
    future_buf: FutureMessageBuffer,
    proposed_rounds: BTreeSet<(BlockHeight, Round)>,
    signed_phases: BTreeSet<(BlockHeight, Round, VotePhase)>,
    active_proposals: BTreeMap<(BlockHeight, Round), (SignedProposal, VerifiedBlockHeader)>,
    verified_headers: BTreeMap<(BlockHeight, Hash256), VerifiedBlockHeader>,
    active_votes: BTreeMap<(BlockHeight, Round, VotePhase), SignedConsensusVote>,
    view_change_pool: BTreeMap<(BlockHeight, Round), BTreeMap<Address, SignedViewChange>>,
    sent_view_changes: BTreeSet<(BlockHeight, Round)>,
    sent_new_views: BTreeSet<(BlockHeight, Round)>,
    active_new_views: BTreeMap<(BlockHeight, Round), SignedNewView>,
    peers: BTreeMap<PeerId, PeerHandle>,
    known_addrs: BTreeSet<String>,
    dialing_addrs: BTreeSet<String>,
    peer_listen_addrs: BTreeMap<PeerId, String>,
    next_conn_id: u64,
    view_changes_total: u64,
    rejected_stale_messages: u64,
    rejected_invalid_messages: u64,
    latest_own_signed_vote: Option<SignedConsensusVote>,
    halted_reason: Option<String>,
}

impl NodeRuntime {
    fn halt_consensus(&mut self, reason: String) {
        if self.halted_reason.is_none() {
            warn!(
                node_id = %self.config.node_id,
                error = %reason,
                "Consensus runtime halted after a safety-critical failure."
            );
            self.halted_reason = Some(reason);
        }
    }

    fn health_snapshot(&self) -> (&'static str, RpcHealthResponse) {
        let halted = self.halted_reason.is_some();
        let http_status = if halted {
            "503 Service Unavailable"
        } else {
            "200 OK"
        };
        let health = RpcHealthResponse {
            status: if halted { "halted" } else { "ok" }.to_string(),
            node_id: self.config.node_id.clone(),
            chain_id: self.config.chain_id.as_str().to_string(),
            consensus_status: CONSENSUS_MATURITY_STATUS.to_string(),
            is_live_network: false,
            data_source: "LOCAL_NODE_RPC".to_string(),
            current_height: self.hstate.height,
            finalized_height: self.finalized_height,
            connected_peers: self.peers.len(),
            halted,
            halted_reason: self.halted_reason.clone(),
        };
        (http_status, health)
    }

    fn status_snapshot(&self) -> NodeRpcStatus {
        let total_blocks = self.finalized_blocks.len();
        let skip = total_blocks.saturating_sub(MAX_RPC_BLOCKS_RETURNED);
        let finalized_blocks = self
            .finalized_blocks
            .values()
            .skip(skip)
            .map(block_summary)
            .collect();
        let latest_finalized_hash = self
            .finalized_blocks
            .get(&self.finalized_height)
            .map(|r| r.block_hash.to_string());
        let wm = self.validator.watermark();

        NodeRpcStatus {
            node_id: self.config.node_id.clone(),
            network: self.config.network.clone(),
            chain_id: self.config.chain_id.as_str().to_string(),
            consensus_status: CONSENSUS_MATURITY_STATUS.to_string(),
            is_live_network: false,
            validator_address: self.validator.address().to_string(),
            peer_id: self.p2p_identity.peer_id.0.clone(),
            p2p_listen_addr: self.p2p_listen_addr.to_string(),
            rpc_listen_addr: self.rpc_listen_addr.to_string(),
            current_height: self.hstate.height,
            current_round: self.hstate.current_round,
            finalized_height: self.finalized_height,
            latest_finalized_hash,
            finalized_blocks,
            connected_peers: self.peers.len(),
            connected_peer_ids: self.peers.keys().map(|p| p.0.clone()).collect(),
            known_peer_addrs: self.known_addrs.iter().cloned().collect(),
            watermark: RpcWatermarkSummary {
                last_height: wm.last_height,
                last_round: wm.last_round,
                last_phase: wm.last_phase,
                last_signed_hash: wm.last_signed_hash.map(|h| h.to_string()),
            },
            view_changes: self.view_changes_total,
            buffered_future_votes: self.future_buf.len(),
            rejected_stale_messages: self.rejected_stale_messages,
            rejected_invalid_messages: self.rejected_invalid_messages,
            latest_signed_vote: self.latest_own_signed_vote.clone(),
            halted: self.halted_reason.is_some(),
            halted_reason: self.halted_reason.clone(),
            target_block_time_ms: self.genesis_target_block_time_ms,
            genesis_hash: self.genesis_hash.clone(),
        }
    }

    fn prometheus_snapshot(&self) -> String {
        let wm = self.validator.watermark();
        let mut metrics = NodeMetrics::initial(wm.last_height, wm.last_round);
        metrics.block_height = self.hstate.height;
        metrics.finalized_height = self.finalized_height;
        metrics.current_round = self.hstate.current_round;
        metrics.view_changes = self.view_changes_total;
        metrics.connected_peers = self.peers.len() as u64;
        metrics.buffered_future_votes = self.future_buf.len() as u64;
        metrics.render_prometheus()
    }

    fn broadcast(&self, msg: NetworkMessage) {
        if self.halted_reason.is_some() {
            return;
        }
        for handle in self.peers.values() {
            let _ = handle.tx.try_send(msg.clone());
        }
    }

    fn prev_finalized_hash(&self) -> Hash256 {
        self.finalized_blocks
            .get(&self.finalized_height)
            .map(|r| r.block_hash)
            .unwrap_or(Hash256::ZERO)
    }

    fn is_self_p2p_addr(&self, addr: &str) -> bool {
        addr == self.p2p_listen_addr.to_string()
            || self
                .config
                .p2p_advertise_addr
                .as_deref()
                .is_some_and(|adv| adv == addr)
    }

    fn try_sign_and_record_vote(
        &mut self,
        height: BlockHeight,
        round: Round,
        phase: VotePhase,
        block_hash: Hash256,
    ) {
        if self.halted_reason.is_some() {
            return;
        }
        if self.signed_phases.contains(&(height, round, phase)) {
            return;
        }
        let Some(model) = self.model.clone() else {
            return;
        };
        if model.active_power_of(&self.validator.address()) == 0 {
            return;
        }
        let prev_hash = self.prev_finalized_hash();
        let Some(header) = self.verified_headers.get(&(height, block_hash)).cloned() else {
            return;
        };
        if !verify_canonical_header(
            &self.config.chain_id,
            &model,
            height,
            round,
            Some(prev_hash),
            &header,
        ) {
            return;
        }

        match self
            .validator
            .prepare_safe_sign_vote(height, round, phase, block_hash)
        {
            Ok((signed_vote, candidate_watermark)) => {
                // Both `hstate` and `SigningWatermark` stay untouched in memory until the single
                // atomic `apply_batch` below persists them together before any broadcast.
                let mut staged = self.hstate.clone();
                if let Err(err) = staged.record_vote(&model, signed_vote.clone()) {
                    self.signed_phases.insert((height, round, phase));
                    warn!(
                        node_id = %self.config.node_id,
                        error = %err,
                        "Failed recording own signed vote."
                    );
                } else {
                    self.commit_staged_vote_state(
                        &model,
                        staged,
                        Some((signed_vote, candidate_watermark)),
                        "persist local vote state and watermark",
                    );
                }
            }
            Err(ValidatorError::DoubleSignPrevented)
            | Err(ValidatorError::RollbackAttempt)
            | Err(ValidatorError::PhaseRollbackAttempt) => {
                // Watermark already covers this or a higher slot; mark handled for this local cycle.
                self.signed_phases.insert((height, round, phase));
                debug!(
                    node_id = %self.config.node_id,
                    height,
                    round,
                    ?phase,
                    "Skipped signing due to persisted SigningWatermark guard."
                );
            }
            Err(err) => {
                self.halt_consensus(format!("write-before-sign storage failure: {err}"));
            }
        }
    }

    fn known_equivocators_for(
        &self,
        height: BlockHeight,
        round: Round,
        phase: VotePhase,
    ) -> BTreeSet<Address> {
        if self.hstate.height != height || self.hstate.current_round != round {
            return BTreeSet::new();
        }
        self.hstate
            .round_state
            .evidence()
            .into_iter()
            .filter(|ev| ev.first_vote.vote.phase == phase)
            .map(|ev| ev.first_vote.vote.voter)
            .collect()
    }

    fn progress_consensus(&mut self) {
        if self.halted_reason.is_some() {
            return;
        }
        let Some(model) = self.model.clone() else {
            return;
        };

        if let Some(max_h) = self.config.max_height {
            if self.finalized_height >= max_h {
                return;
            }
        }

        let height = self.hstate.height;
        let round = self.hstate.current_round;
        let now = now_ms();

        // Drain any already-verified future votes that belong to the active (height, round)
        let ready = self.future_buf.drain_ready(height, round);
        for v in ready {
            let mut staged = self.hstate.clone();
            match staged.record_vote(&model, v) {
                Ok(()) => {
                    self.commit_staged_vote_state(
                        &model,
                        staged,
                        None,
                        "persist buffered vote replay",
                    );
                    if self.halted_reason.is_some() || self.hstate.height != height {
                        return;
                    }
                }
                Err(err) => {
                    debug!(
                        node_id = %self.config.node_id,
                        error = %err,
                        "Buffered vote rejected on replay."
                    );
                }
            }
        }

        // Wait briefly after prior finalization before proposing next height
        let ready_for_height = self.finalized_height == 0
            || now.saturating_sub(self.last_finalized_at_ms) >= self.config.block_interval_ms;

        if ready_for_height && self.hstate.finalized_hash.is_none() {
            let prev_hash = self.prev_finalized_hash();
            // If we are the deterministic proposer for (height, round), create and broadcast
            // a proposal carrying its verified canonical header origin.
            if let Ok(proposer) = model.select_proposer_round_robin(height, round) {
                if proposer == self.validator.address()
                    && !self.proposed_rounds.contains(&(height, round))
                {
                    let candidate = if let Some(locked) = self.hstate.locked_hash {
                        self.verified_headers.get(&(height, locked)).cloned()
                    } else {
                        let block_hash = derive_candidate_block_hash(
                            &self.config.chain_id,
                            height,
                            round,
                            proposer,
                            prev_hash,
                        );
                        Some(VerifiedBlockHeader {
                            height,
                            prev_block_hash: prev_hash,
                            header_round: round,
                            header_proposer: proposer,
                            block_hash,
                        })
                    };
                    if let Some(header) = candidate {
                        if verify_canonical_header(
                            &self.config.chain_id,
                            &model,
                            height,
                            round,
                            Some(prev_hash),
                            &header,
                        ) {
                            if let Ok(signed_prop) = self.validator.sign_proposal(
                                height,
                                round,
                                header.block_hash,
                                self.hstate.locked_qc.clone(),
                            ) {
                                self.proposed_rounds.insert((height, round));
                                self.verified_headers
                                    .insert((height, header.block_hash), header.clone());
                                self.active_proposals
                                    .insert((height, round), (signed_prop.clone(), header.clone()));
                                let built_body = build_candidate_block(
                                    BlockBuildParams {
                                        chain_id: self.config.chain_id.clone(),
                                        parent_hash: header.prev_block_hash,
                                        parent_height: self.finalized_height,
                                        round: header.header_round,
                                        timestamp_ms: now,
                                        proposer: header.header_proposer,
                                    },
                                    &self.exec_state,
                                    self.mempool.select_for_block(kyrax_core::MAX_BLOCK_TXS),
                                );
                                if let Ok(executed) = built_body {
                                    if let Ok(encoded_block) = bincode::DefaultOptions::new()
                                        .with_fixint_encoding()
                                        .with_limit(MAX_P2P_BLOCK_BODY_BYTES as u64)
                                        .serialize(&executed.block)
                                    {
                                        self.verified_block_bodies
                                            .insert((height, header.block_hash), executed);
                                        self.broadcast(NetworkMessage::BlockBody {
                                            height,
                                            block_hash: header.block_hash,
                                            encoded_block,
                                        });
                                    }
                                }
                                self.broadcast(NetworkMessage::BlockProposal {
                                    proposal: signed_prop,
                                    prev_block_hash: header.prev_block_hash,
                                    header_round: header.header_round,
                                    header_proposer: header.header_proposer,
                                });
                                self.try_sign_and_record_vote(
                                    height,
                                    round,
                                    VotePhase::Prepare,
                                    header.block_hash,
                                );
                            }
                        }
                    }
                }
            }
            if !self
                .signed_phases
                .contains(&(height, round, VotePhase::Prepare))
            {
                if let Some((prop, header)) = self.active_proposals.get(&(height, round)).cloned() {
                    let allowed = self
                        .hstate
                        .locked_hash
                        .is_none_or(|locked| prop.proposal.block_hash == locked);
                    let valid_header = verify_canonical_header(
                        &self.config.chain_id,
                        &model,
                        height,
                        round,
                        Some(prev_hash),
                        &header,
                    ) && header.block_hash == prop.proposal.block_hash;
                    if allowed && valid_header {
                        self.verified_headers
                            .insert((height, header.block_hash), header);
                        self.try_sign_and_record_vote(
                            height,
                            round,
                            VotePhase::Prepare,
                            prop.proposal.block_hash,
                        );
                    }
                }
            }
        }

        // Advance PreCommit when Prepare quorum locks a hash
        if let Some(locked) = self.hstate.round_state.locked_hash {
            self.try_sign_and_record_vote(height, round, VotePhase::PreCommit, locked);
        }

        // Advance Commit when PreCommit quorum locks precommitted_hash and header is verified
        if let Some(precommitted) = self.hstate.round_state.precommitted_hash {
            if self.verified_headers.contains_key(&(height, precommitted)) {
                self.try_sign_and_record_vote(height, round, VotePhase::Commit, precommitted);
            } else {
                self.broadcast(NetworkMessage::SyncRequest {
                    from_height: self.finalized_height.saturating_add(1),
                    max_blocks: 32,
                });
            }
        }

        // Finalize block once Commit quorum is achieved and origin header is verified
        if let Some(finalized_hash) = self.hstate.finalized_hash {
            if let Ok(commit_qc) = self.hstate.round_state.build_quorum_certificate(
                &model,
                VotePhase::Commit,
                finalized_hash,
            ) {
                if let Some(header) = self
                    .verified_headers
                    .get(&(height, finalized_hash))
                    .cloned()
                {
                    self.commit_finalized_block(
                        height,
                        header.prev_block_hash,
                        header.header_round,
                        header.header_proposer,
                        finalized_hash,
                        commit_qc,
                        true,
                        true,
                    );
                } else {
                    self.broadcast(NetworkMessage::SyncRequest {
                        from_height: self.finalized_height.saturating_add(1),
                        max_blocks: 32,
                    });
                }
                return;
            }
        }

        // Handle round timeout -> ViewChange -> NewView with backoff escalation if round remains stalled
        if let Some(next_round) = self.timeout_driver.triggered_next_round(now) {
            self.timeout_driver.enter_round(next_round, now);
            if self.sent_view_changes.insert((height, next_round)) {
                if let Ok(vc) = self.validator.sign_view_change(
                    height,
                    next_round,
                    self.hstate.locked_qc.clone(),
                ) {
                    let sender = vc.message.sender;
                    self.view_change_pool
                        .entry((height, next_round))
                        .or_default()
                        .insert(sender, vc.clone());
                    self.broadcast(NetworkMessage::ViewChange(vc));
                }
            }
            self.try_emit_new_view(height, next_round, &model);
        }
    }

    fn prune_round_state_at_height(&mut self, height: BlockHeight, new_round: Round) {
        self.view_change_pool
            .retain(|(h, r), _| *h > height || (*h == height && *r > new_round));
        self.active_new_views
            .retain(|(h, r), _| *h > height || (*h == height && *r >= new_round));
        self.sent_view_changes
            .retain(|(h, r)| *h > height || (*h == height && *r >= new_round));
        self.sent_new_views
            .retain(|(h, r)| *h > height || (*h == height && *r >= new_round));
        self.future_buf.prune_below(height, new_round);
    }

    fn warn_if_conflicting_proposal(
        &self,
        height: BlockHeight,
        round: Round,
        incoming_hash: Hash256,
        scope: &str,
    ) {
        let Some((existing, _)) = self.active_proposals.get(&(height, round)) else {
            return;
        };
        if existing.proposal.block_hash != incoming_hash {
            warn!(
                node_id = %self.config.node_id,
                height,
                round,
                scope,
                existing_hash = %existing.proposal.block_hash,
                incoming_hash = %incoming_hash,
                "Conflicting block proposal observed for (height, round)."
            );
        }
    }

    fn try_emit_new_view(&mut self, height: BlockHeight, new_round: Round, model: &QuorumModel) {
        if self.halted_reason.is_some() || self.sent_new_views.contains(&(height, new_round)) {
            return;
        }
        let Ok(expected_proposer) = model.select_proposer_round_robin(height, new_round) else {
            return;
        };
        if expected_proposer != self.validator.address() {
            return;
        }
        let Some(vcs_map) = self.view_change_pool.get(&(height, new_round)) else {
            return;
        };
        let mut power = 0u128;
        for addr in vcs_map.keys() {
            power = power.saturating_add(u128::from(model.active_power_of(addr)));
        }
        let Ok(threshold) = model.supermajority_threshold() else {
            return;
        };
        if power < threshold {
            return;
        }
        let vcs: Vec<SignedViewChange> = vcs_map.values().cloned().collect();
        if let Ok(nv) = self
            .validator
            .build_and_sign_new_view(height, new_round, vcs, model)
        {
            let mut staged = self.hstate.clone();
            if staged.apply_new_view(nv.clone(), model).is_ok() {
                match save_height_state_and_headers(
                    &mut self.store,
                    &staged,
                    &self.verified_headers,
                ) {
                    Ok(()) => {
                        self.sent_new_views.insert((height, new_round));
                        self.hstate = staged;
                        self.prune_round_state_at_height(height, new_round);
                        self.active_new_views
                            .insert((height, new_round), nv.clone());
                        self.view_changes_total += 1;
                        self.timeout_driver.enter_round(new_round, now_ms());
                        self.broadcast(NetworkMessage::NewView(nv));
                    }
                    Err(err) => self.halt_consensus(format!("persist local NewView state: {err}")),
                }
            }
        }
    }

    /// Persists a staged `HeightConsensusState` after `record_vote`.
    /// When `staged` reaches a `Commit` quorum (`finalized_hash.is_some()`), atomically commits
    /// the finalized block, `LATEST_HEIGHT_KEY`, `LATEST_STATE_ROOT_KEY`, and fresh `next_hstate`
    /// (plus `watermark` for our own vote) so `CONSENSUS_HEIGHT_STATE_KEY` never stores a
    /// half-finalized snapshot that fails restart recovery.
    fn commit_staged_vote_state(
        &mut self,
        model: &QuorumModel,
        staged: HeightConsensusState,
        own_vote: Option<(SignedConsensusVote, SigningWatermark)>,
        context: &str,
    ) -> bool {
        if staged.finalized_hash.is_some() {
            return self.commit_staged_finalization(model, &staged, own_vote);
        }
        match own_vote {
            Some((signed_vote, candidate_watermark)) => {
                self.commit_own_nonfinal_vote(staged, signed_vote, candidate_watermark, context)
            }
            None => match save_height_state_and_headers(
                &mut self.store,
                &staged,
                &self.verified_headers,
            ) {
                Ok(()) => {
                    self.hstate = staged;
                    true
                }
                Err(err) => {
                    self.halt_consensus(format!("{context}: {err}"));
                    false
                }
            },
        }
    }

    fn commit_staged_finalization(
        &mut self,
        model: &QuorumModel,
        staged: &HeightConsensusState,
        own_vote: Option<(SignedConsensusVote, SigningWatermark)>,
    ) -> bool {
        let Some(finalized_hash) = staged.finalized_hash else {
            return false;
        };
        let height = staged.height;
        let key = (height, finalized_hash);
        let header = self.verified_headers.get(&key).cloned();
        let commit_qc = staged
            .round_state
            .build_quorum_certificate(model, VotePhase::Commit, finalized_hash)
            .ok();
        let (Some(header), Some(commit_qc)) = (header, commit_qc) else {
            // Do not persist a finalized height-state snapshot without its header/block commit.
            self.broadcast(NetworkMessage::SyncRequest {
                from_height: self.finalized_height.saturating_add(1),
                max_blocks: 32,
            });
            return false;
        };
        let record = FinalizedBlockRecord {
            height,
            prev_block_hash: header.prev_block_hash,
            round: commit_qc.round,
            header_round: header.header_round,
            proposer: header.header_proposer,
            block_hash: finalized_hash,
            commit_qc,
        };
        let wm_ref = own_vote.as_ref().map(|(_, wm)| wm);
        if !self.finalize_record_atomic(record, wm_ref, true, true) {
            return false;
        }
        if let Some((signed_vote, candidate_watermark)) = own_vote {
            self.validator
                .install_signing_watermark(candidate_watermark);
            self.latest_own_signed_vote = Some(signed_vote.clone());
            self.broadcast(NetworkMessage::ConsensusVote(signed_vote));
        }
        true
    }

    fn commit_own_nonfinal_vote(
        &mut self,
        staged: HeightConsensusState,
        signed_vote: SignedConsensusVote,
        candidate_watermark: SigningWatermark,
        context: &str,
    ) -> bool {
        let snapshot_result = staged
            .to_bytes()
            .map_err(|err| ValidatorError::PersistenceError(err.to_string()));
        let watermark_result = bincode::serialize(&candidate_watermark)
            .map_err(|err| ValidatorError::PersistenceError(err.to_string()));
        let header_meta_result = serialize_verified_headers(staged.height, &self.verified_headers)
            .map_err(|err| ValidatorError::PersistenceError(err.to_string()));
        match (snapshot_result, watermark_result, header_meta_result) {
            (Ok(snapshot), Ok(watermark), Ok(header_meta)) => {
                match self.store.apply_batch(vec![
                    BatchOp::Put {
                        namespace: StorageNamespace::ValidatorState,
                        key: CONSENSUS_HEIGHT_STATE_KEY.to_vec(),
                        value: snapshot,
                    },
                    BatchOp::Put {
                        namespace: StorageNamespace::ValidatorState,
                        key: VALIDATOR_WATERMARK_KEY.to_vec(),
                        value: watermark,
                    },
                    BatchOp::Put {
                        namespace: StorageNamespace::ValidatorState,
                        key: CONSENSUS_HEADER_META_KEY.to_vec(),
                        value: header_meta,
                    },
                ]) {
                    Ok(()) => {
                        let key = (
                            signed_vote.vote.height,
                            signed_vote.vote.round,
                            signed_vote.vote.phase,
                        );
                        self.hstate = staged;
                        self.validator
                            .install_signing_watermark(candidate_watermark);
                        self.signed_phases.insert(key);
                        self.latest_own_signed_vote = Some(signed_vote.clone());
                        self.active_votes.insert(key, signed_vote.clone());
                        self.broadcast(NetworkMessage::ConsensusVote(signed_vote));
                        true
                    }
                    Err(err) => {
                        self.halt_consensus(format!("{context}: {err}"));
                        false
                    }
                }
            }
            (Err(err), _, _) | (_, Err(err), _) | (_, _, Err(err)) => {
                self.halt_consensus(format!("serialize local vote state: {err}"));
                false
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_finalized_block(
        &mut self,
        height: BlockHeight,
        prev_block_hash: Hash256,
        header_round: Round,
        proposer: Address,
        block_hash: Hash256,
        commit_qc: QuorumCertificate,
        broadcast_sync: bool,
        halt_on_inconsistency: bool,
    ) {
        let record = FinalizedBlockRecord {
            height,
            prev_block_hash,
            round: commit_qc.round,
            header_round,
            proposer,
            block_hash,
            commit_qc,
        };
        let _ = self.finalize_record_atomic(record, None, broadcast_sync, halt_on_inconsistency);
    }

    fn finalize_record_atomic(
        &mut self,
        record: FinalizedBlockRecord,
        watermark: Option<&SigningWatermark>,
        broadcast_sync: bool,
        halt_on_inconsistency: bool,
    ) -> bool {
        let height = record.height;
        if self.halted_reason.is_some() || height <= self.finalized_height {
            return false;
        }
        let Some(model) = self.model.as_ref() else {
            if halt_on_inconsistency {
                self.halt_consensus("cannot finalize without validator model".into());
            } else {
                self.rejected_invalid_messages += 1;
            }
            return false;
        };
        let round = record.commit_qc.round;
        if height != self.finalized_height.saturating_add(1)
            || record
                .commit_qc
                .verify(&self.config.chain_id, model)
                .is_err()
            || record.commit_qc.phase != VotePhase::Commit
            || record.commit_qc.height != height
            || record.commit_qc.block_hash != record.block_hash
            || record.header_round > round
            || record.round != round
        {
            if halt_on_inconsistency {
                self.halt_consensus("refusing inconsistent finalized block/QC".into());
            } else {
                self.rejected_invalid_messages += 1;
            }
            return false;
        }
        let header_round = record.header_round;
        let expected_proposer = match model.select_proposer_round_robin(height, header_round) {
            Ok(address) => address,
            Err(err) => {
                if halt_on_inconsistency {
                    self.halt_consensus(format!("cannot derive finalized proposer: {err}"));
                } else {
                    self.rejected_invalid_messages += 1;
                }
                return false;
            }
        };
        let expected_prev_hash = self.prev_finalized_hash();
        let derived_hash = derive_candidate_block_hash(
            &self.config.chain_id,
            height,
            record.header_round,
            record.proposer,
            record.prev_block_hash,
        );
        if record.proposer != expected_proposer
            || record.prev_block_hash != expected_prev_hash
            || derived_hash != record.block_hash
        {
            if halt_on_inconsistency {
                self.halt_consensus("finalized block hash does not match canonical header".into());
            } else {
                self.rejected_invalid_messages += 1;
            }
            return false;
        }
        let next_height = height + 1;
        let next_hstate = HeightConsensusState::new(self.config.chain_id.clone(), next_height);
        let executed_block = self
            .verified_block_bodies
            .get(&(height, record.block_hash))
            .cloned();
        if let Err(err) = save_finalized_block_with_execution(
            &mut self.store,
            &record,
            &next_hstate,
            watermark,
            executed_block.as_ref(),
        ) {
            self.halt_consensus(format!("persist finalized block: {err}"));
            return false;
        }
        if let Some(exec) = executed_block {
            let committed_hashes: Vec<Hash256> = exec.receipts.iter().map(|r| r.tx_hash).collect();
            self.mempool.remove_committed(&committed_hashes);
            for (addr, acct) in &exec.next_state.accounts {
                self.mempool.prune_below_nonce(*addr, acct.nonce);
            }
            self.exec_state = exec.next_state;
        }
        let sync_msg = broadcast_sync.then(|| NetworkMessage::SyncResponse {
            height,
            prev_block_hash: record.prev_block_hash,
            round,
            header_round: record.header_round,
            proposer: record.proposer,
            block_hash: record.block_hash,
            commit_qc: record.commit_qc.clone(),
        });
        let block_hash = record.block_hash;
        self.finalized_blocks.insert(height, record);
        self.finalized_height = height;
        self.last_finalized_at_ms = now_ms();

        self.hstate = next_hstate;
        self.timeout_driver
            .enter_round(0, self.last_finalized_at_ms);
        self.future_buf.prune_below(next_height, 0);
        self.proposed_rounds.retain(|(h, _)| *h >= next_height);
        self.signed_phases.retain(|(h, _, _)| *h >= next_height);
        self.active_proposals.retain(|(h, _), _| *h >= next_height);
        self.verified_headers.retain(|(h, _), _| *h >= next_height);
        self.verified_block_bodies
            .retain(|(h, _), _| *h >= next_height);
        self.active_votes.retain(|(h, _, _), _| *h >= next_height);
        self.view_change_pool.retain(|(h, _), _| *h >= next_height);
        self.sent_view_changes.retain(|(h, _)| *h >= next_height);
        self.sent_new_views.retain(|(h, _)| *h >= next_height);
        self.active_new_views.retain(|(h, _), _| *h >= next_height);
        if let Some(msg) = sync_msg {
            self.broadcast(msg);
        }

        info!(
            node_id = %self.config.node_id,
            finalized_height = height,
            finalized_hash = %block_hash,
            header_round,
            commit_round = round,
            "Finalized block persisted with verified Commit QC."
        );
        true
    }

    fn handle_network_message(&mut self, from_peer: PeerId, msg: NetworkMessage) {
        if self.halted_reason.is_some() {
            if let NetworkMessage::Ping(n) = msg {
                if let Some(handle) = self.peers.get(&from_peer) {
                    let _ = handle.tx.try_send(NetworkMessage::Pong(n));
                }
            }
            return;
        }
        match msg {
            NetworkMessage::PeerAnnounce {
                listen_addr,
                peer_id,
            } => {
                let trimmed = listen_addr.trim();
                if peer_id != self.p2p_identity.peer_id && !trimmed.is_empty() {
                    if !crate::is_valid_peer_addr(trimmed) {
                        self.rejected_invalid_messages += 1;
                    } else if !self.is_self_p2p_addr(trimmed) {
                        let addr_owned = trimmed.to_string();
                        self.peer_listen_addrs.insert(peer_id, addr_owned.clone());
                        if self.known_addrs.len() < MAX_KNOWN_PEER_ADDRS
                            && self.known_addrs.insert(addr_owned)
                        {
                            let list: Vec<String> = self.known_addrs.iter().cloned().collect();
                            self.broadcast(NetworkMessage::PeerList(list));
                        }
                    }
                }
            }
            NetworkMessage::PeerList(addrs) => {
                let mut added = false;
                for addr in addrs.into_iter().take(MAX_KNOWN_PEER_ADDRS) {
                    if self.known_addrs.len() >= MAX_KNOWN_PEER_ADDRS {
                        break;
                    }
                    let trimmed = addr.trim();
                    if crate::is_valid_peer_addr(trimmed)
                        && !self.is_self_p2p_addr(trimmed)
                        && self.known_addrs.insert(trimmed.to_string())
                    {
                        added = true;
                    }
                }
                if added {
                    let list: Vec<String> = self.known_addrs.iter().cloned().collect();
                    self.broadcast(NetworkMessage::PeerList(list));
                }
            }
            NetworkMessage::Ping(n) => {
                if let Some(handle) = self.peers.get(&from_peer) {
                    let _ = handle.tx.try_send(NetworkMessage::Pong(n));
                }
            }
            NetworkMessage::Pong(_) => {}
            NetworkMessage::SyncRequest {
                from_height,
                max_blocks,
            } => {
                if let Some(handle) = self.peers.get(&from_peer) {
                    let limit = usize::from(max_blocks.min(64));
                    for rec in self
                        .finalized_blocks
                        .range(from_height..)
                        .take(limit)
                        .map(|(_, r)| r)
                    {
                        let _ = handle.tx.try_send(NetworkMessage::SyncResponse {
                            height: rec.height,
                            prev_block_hash: rec.prev_block_hash,
                            round: rec.round,
                            header_round: rec.header_round,
                            proposer: rec.proposer,
                            block_hash: rec.block_hash,
                            commit_qc: rec.commit_qc.clone(),
                        });
                    }
                }
            }
            NetworkMessage::SyncResponse {
                height,
                prev_block_hash,
                round,
                header_round,
                proposer,
                block_hash,
                commit_qc,
            } => {
                if height <= self.finalized_height {
                    self.rejected_stale_messages += 1;
                    return;
                }
                let Some(model) = self.model.clone() else {
                    return;
                };
                if height != self.finalized_height.saturating_add(1) {
                    self.rejected_invalid_messages += 1;
                    return;
                }
                let expected_proposer =
                    model.select_proposer_round_robin(height, header_round).ok();
                let eq_set = self.known_equivocators_for(height, round, VotePhase::Commit);
                let qc_invalid = commit_qc
                    .verify_excluding(&self.config.chain_id, &model, &eq_set)
                    .is_err();
                if header_round > round
                    || qc_invalid
                    || commit_qc.phase != VotePhase::Commit
                    || commit_qc.height != height
                    || commit_qc.round != round
                    || commit_qc.block_hash != block_hash
                    || prev_block_hash != self.prev_finalized_hash()
                    || expected_proposer != Some(proposer)
                    || derive_candidate_block_hash(
                        &self.config.chain_id,
                        height,
                        header_round,
                        proposer,
                        prev_block_hash,
                    ) != block_hash
                {
                    self.rejected_invalid_messages += 1;
                    return;
                }
                self.commit_finalized_block(
                    height,
                    prev_block_hash,
                    header_round,
                    proposer,
                    block_hash,
                    commit_qc,
                    false,
                    false,
                );
            }
            NetworkMessage::QuorumCertificate(qc) => {
                let Some(model) = self.model.clone() else {
                    return;
                };
                let eq_set = self.known_equivocators_for(qc.height, qc.round, qc.phase);
                if qc
                    .verify_excluding(&self.config.chain_id, &model, &eq_set)
                    .is_err()
                {
                    self.rejected_invalid_messages += 1;
                    return;
                }
                // A bare QC carries no parent hash/header. It cannot advance finalized
                // state; request the corresponding header-bearing SyncResponse instead.
                if qc.phase == VotePhase::Commit && qc.height > self.finalized_height {
                    if let Some(handle) = self.peers.get(&from_peer) {
                        let _ = handle.tx.try_send(NetworkMessage::SyncRequest {
                            from_height: self.finalized_height.saturating_add(1),
                            max_blocks: 32,
                        });
                    }
                }
            }
            NetworkMessage::BlockProposal {
                proposal: prop,
                prev_block_hash,
                header_round,
                header_proposer,
            } => {
                let Some(model) = self.model.clone() else {
                    return;
                };
                if prop.verify(&self.config.chain_id, &model).is_err() {
                    self.rejected_invalid_messages += 1;
                    return;
                }
                let h = prop.proposal.height;
                let r = prop.proposal.round;
                if h < self.hstate.height {
                    self.rejected_stale_messages += 1;
                    return;
                }
                // Cross-round origin header checks: a re-proposal from an older round MUST carry
                // a verified Prepare QC for the same block_hash at `header_round <= qc.round < r`.
                let origin_ok = if header_round == r {
                    header_proposer == prop.proposal.proposer
                } else if header_round < r {
                    prop.proposal.justification_qc.as_ref().is_some_and(|qc| {
                        qc.height == h
                            && qc.phase == VotePhase::Prepare
                            && qc.block_hash == prop.proposal.block_hash
                            && header_round <= qc.round
                            && qc.round < r
                    })
                } else {
                    false
                };
                let header = VerifiedBlockHeader {
                    height: h,
                    prev_block_hash,
                    header_round,
                    header_proposer,
                    block_hash: prop.proposal.block_hash,
                };
                let expected_prev = if h == self.hstate.height {
                    Some(self.prev_finalized_hash())
                } else {
                    None
                };
                if !origin_ok
                    || !verify_canonical_header(
                        &self.config.chain_id,
                        &model,
                        h,
                        r,
                        expected_prev,
                        &header,
                    )
                {
                    self.rejected_invalid_messages += 1;
                    return;
                }
                if h == self.hstate.height && r < self.hstate.current_round {
                    let bh = prop.proposal.block_hash;
                    if self.hstate.locked_hash == Some(bh)
                        && !self.verified_headers.contains_key(&(h, bh))
                    {
                        self.verified_headers.insert((h, bh), header);
                        if let Err(err) = save_height_state_and_headers(
                            &mut self.store,
                            &self.hstate,
                            &self.verified_headers,
                        ) {
                            self.halt_consensus(format!(
                                "persist recovered locked header state: {err}"
                            ));
                        }
                    } else {
                        self.rejected_stale_messages += 1;
                    }
                    return;
                }
                if h == self.hstate.height && r == self.hstate.current_round {
                    if self
                        .hstate
                        .locked_hash
                        .is_some_and(|locked| prop.proposal.block_hash != locked)
                    {
                        self.rejected_invalid_messages += 1;
                        return;
                    }
                    let bh = prop.proposal.block_hash;
                    let is_new = self
                        .verified_headers
                        .insert((h, bh), header.clone())
                        .is_none();
                    self.warn_if_conflicting_proposal(h, r, bh, "active");
                    self.active_proposals.insert((h, r), (prop, header));
                    if is_new && self.signed_phases.contains(&(h, r, VotePhase::Prepare)) {
                        if let Err(err) = save_height_state_and_headers(
                            &mut self.store,
                            &self.hstate,
                            &self.verified_headers,
                        ) {
                            self.halt_consensus(format!("persist verified header state: {err}"));
                            return;
                        }
                    }
                    self.try_sign_and_record_vote(h, r, VotePhase::Prepare, bh);
                } else if h <= self.hstate.height.saturating_add(4)
                    && r <= self
                        .hstate
                        .current_round
                        .saturating_add(MAX_FUTURE_ROUND_LOOKAHEAD)
                    && self.active_proposals.len() < MAX_ACTIVE_PROPOSALS
                    && self.verified_headers.len() < MAX_FUTURE_HEADERS
                {
                    let bh = prop.proposal.block_hash;
                    self.warn_if_conflicting_proposal(h, r, bh, "future");
                    self.verified_headers.insert((h, bh), header.clone());
                    self.active_proposals.insert((h, r), (prop, header));
                }
            }
            NetworkMessage::ConsensusVote(vote) => {
                let Some(model) = self.model.clone() else {
                    return;
                };
                if vote.verify(&self.config.chain_id).is_err()
                    || model.active_power_of(&vote.vote.voter) == 0
                {
                    self.rejected_invalid_messages += 1;
                    return;
                }
                let vh = vote.vote.height;
                let vr = vote.vote.round;
                if vh < self.hstate.height
                    || (vh == self.hstate.height && vr < self.hstate.current_round)
                {
                    self.rejected_stale_messages += 1;
                    return;
                }
                if vh > self.hstate.height
                    || (vh == self.hstate.height && vr > self.hstate.current_round)
                {
                    match self.future_buf.push(
                        &self.config.chain_id,
                        &model,
                        self.hstate.height,
                        self.hstate.current_round,
                        vote,
                    ) {
                        Ok(()) => {}
                        Err(NetworkError::StaleMessage) => self.rejected_stale_messages += 1,
                        Err(_) => self.rejected_invalid_messages += 1,
                    }
                    return;
                }

                let mut staged = self.hstate.clone();
                match staged.record_vote(&model, vote) {
                    Ok(()) => {
                        self.commit_staged_vote_state(
                            &model,
                            staged,
                            None,
                            "persist inbound vote state",
                        );
                    }
                    Err(_) => {
                        self.rejected_invalid_messages += 1;
                    }
                }
            }
            NetworkMessage::ViewChange(vc) => {
                let Some(model) = self.model.clone() else {
                    return;
                };
                let vh = vc.message.height;
                let vr = vc.message.new_round;
                if vh < self.hstate.height
                    || (vh == self.hstate.height && vr <= self.hstate.current_round)
                {
                    self.rejected_stale_messages += 1;
                    return;
                }
                if vh != self.hstate.height {
                    return;
                }
                let max_round = self
                    .hstate
                    .current_round
                    .saturating_add(MAX_FUTURE_ROUND_LOOKAHEAD);
                if vr > max_round {
                    self.rejected_invalid_messages += 1;
                    return;
                }
                let slot = (vh, vr);
                if !self.view_change_pool.contains_key(&slot)
                    && self.view_change_pool.len() >= MAX_VIEW_CHANGE_SLOTS
                {
                    self.rejected_invalid_messages += 1;
                    return;
                }
                if vc.verify(&self.config.chain_id, &model).is_err() {
                    self.rejected_invalid_messages += 1;
                    return;
                }
                let sender = vc.message.sender;
                self.view_change_pool
                    .entry(slot)
                    .or_default()
                    .insert(sender, vc);
                self.try_emit_new_view(vh, vr, &model);
            }
            NetworkMessage::NewView(nv) => {
                let Some(model) = self.model.clone() else {
                    return;
                };
                let nh = nv.message.height;
                let new_r = nv.message.new_round;
                if nh < self.hstate.height
                    || (nh == self.hstate.height && new_r <= self.hstate.current_round)
                {
                    self.rejected_stale_messages += 1;
                    return;
                }
                if nh != self.hstate.height {
                    return;
                }
                if nv.verify(&self.config.chain_id, &model).is_err() {
                    self.rejected_invalid_messages += 1;
                    return;
                }
                let mut staged = self.hstate.clone();
                if staged.apply_new_view(nv.clone(), &model).is_ok() {
                    if let Err(err) = save_height_state_and_headers(
                        &mut self.store,
                        &staged,
                        &self.verified_headers,
                    ) {
                        self.halt_consensus(format!("persist inbound NewView state: {err}"));
                    } else {
                        self.hstate = staged;
                        self.prune_round_state_at_height(nh, new_r);
                        self.active_new_views.insert((nh, new_r), nv);
                        self.view_changes_total += 1;
                        self.timeout_driver.enter_round(new_r, now_ms());
                    }
                }
            }
            NetworkMessage::TransactionPayload(bytes) => {
                if bytes.len() > DEFAULT_MAX_TX_BYTES {
                    self.rejected_invalid_messages += 1;
                    return;
                }
                let decoded = bincode::DefaultOptions::new()
                    .with_fixint_encoding()
                    .with_limit(DEFAULT_MAX_TX_BYTES as u64)
                    .deserialize::<kyrax_core::SignedTransaction>(&bytes);
                match decoded {
                    Ok(tx) => match self.mempool.insert(tx) {
                        Ok(_) => self.broadcast(NetworkMessage::TransactionPayload(bytes)),
                        Err(_) => self.rejected_invalid_messages += 1,
                    },
                    Err(_) => self.rejected_invalid_messages += 1,
                }
            }
            NetworkMessage::BlockBody {
                height,
                block_hash,
                encoded_block,
            } => {
                if encoded_block.len() > MAX_P2P_BLOCK_BODY_BYTES {
                    self.rejected_invalid_messages += 1;
                    return;
                }
                if height != self.finalized_height.saturating_add(1) {
                    self.rejected_stale_messages += 1;
                    return;
                }
                let decoded = bincode::DefaultOptions::new()
                    .with_fixint_encoding()
                    .with_limit(MAX_P2P_BLOCK_BODY_BYTES as u64)
                    .deserialize::<kyrax_core::Block>(&encoded_block);
                let Ok(block) = decoded else {
                    self.rejected_invalid_messages += 1;
                    return;
                };
                let parent_hash = self.prev_finalized_hash();
                match validate_and_execute_block(
                    &self.config.chain_id,
                    parent_hash,
                    self.finalized_height,
                    &self.exec_state,
                    &block,
                ) {
                    Ok(executed) if executed.header_hash == block_hash => {
                        self.verified_block_bodies
                            .insert((height, block_hash), executed);
                    }
                    _ => {
                        self.rejected_invalid_messages += 1;
                    }
                }
            }
            NetworkMessage::Handshake { .. }
            | NetworkMessage::NewTransactionHash(_)
            | NetworkMessage::NewBlockHash { .. } => {}
        }
    }
}

fn spawn_peer_connection_tasks(
    conn: NoiseTcpConnection,
    is_inbound: bool,
    rate_limiter: Arc<StdMutex<PeerRateLimiter>>,
    event_tx: mpsc::Sender<InboundEvent>,
    conn_id: u64,
) {
    let remote_peer = conn.peer_id().clone();
    let (mut reader, mut writer) = conn.into_split();
    let (out_tx, mut out_rx) = mpsc::channel::<NetworkMessage>(256);

    tokio::spawn(async move {
        let connected = InboundEvent::PeerConnected {
            peer_id: remote_peer.clone(),
            conn_id,
            is_inbound,
            writer_tx: out_tx,
        };
        if event_tx.send(connected).await.is_err() {
            return;
        }

        let writer_task = tokio::spawn(async move {
            while let Some(msg) = out_rx.recv().await {
                if writer.send_message(&msg).await.is_err() {
                    break;
                }
            }
        });

        loop {
            match reader.recv_message(Some(rate_limiter.as_ref())).await {
                Ok(msg) => {
                    let ev = InboundEvent::Message {
                        from_peer: remote_peer.clone(),
                        msg: Box::new(msg),
                    };
                    match event_tx.try_send(ev) {
                        Ok(()) | Err(mpsc::error::TrySendError::Full(_)) => {}
                        Err(mpsc::error::TrySendError::Closed(_)) => break,
                    }
                }
                Err(NetworkError::ReplayDetected) | Err(NetworkError::RateLimited) => {
                    let _ = event_tx.try_send(InboundEvent::RejectedInbound { is_stale: true });
                }
                Err(NetworkError::PayloadTooLarge { .. }) | Err(NetworkError::Serialization(_)) => {
                    let _ = event_tx.try_send(InboundEvent::RejectedInbound { is_stale: false });
                    break;
                }
                Err(_) => break,
            }
        }
        writer_task.abort();
        let _ = event_tx
            .send(InboundEvent::PeerDisconnected {
                peer_id: remote_peer,
                conn_id,
            })
            .await;
    });
}

fn parse_rpc_address(value: &str) -> Option<Address> {
    let encoded = value.strip_prefix("kyx1_")?;
    if encoded.len() != 64 {
        return None;
    }

    let mut raw = [0u8; 32];
    for (index, byte) in raw.iter_mut().enumerate() {
        let start = index.checked_mul(2)?;
        let end = start.checked_add(2)?;
        let pair = encoded.get(start..end)?;
        *byte = u8::from_str_radix(pair, 16).ok()?;
    }

    Some(Address::from_bytes(raw))
}

async fn handle_http_request(
    mut stream: tokio::net::TcpStream,
    peer_ip: IpAddr,
    runtime: Arc<AsyncMutex<NodeRuntime>>,
    http_limiter: Arc<StdMutex<HttpRateLimiter>>,
    metrics_only: bool,
) {
    let allowed = http_limiter
        .lock()
        .map(|mut lim| lim.allow(peer_ip, now_ms() / 1_000))
        .unwrap_or(false);
    if !allowed {
        let resp = concat!(
            "HTTP/1.1 429 Too Many Requests\r\n",
            "Content-Type: application/json\r\n",
            "Connection: close\r\n\r\n",
            "{\"error\":\"rate limit exceeded\"}"
        );
        let _ = stream.write_all(resp.as_bytes()).await;
        return;
    }

    let mut request = Vec::with_capacity(2048);
    let header_end = loop {
        if request.len() > MAX_HTTP_HEADER_BYTES {
            let _ = stream
                .write_all(b"HTTP/1.1 413 Payload Too Large\r\nConnection: close\r\n\r\n")
                .await;
            return;
        }
        if let Some(pos) = request.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        let mut chunk = [0u8; 2048];
        let read = match tokio::time::timeout(Duration::from_secs(2), stream.read(&mut chunk)).await
        {
            Ok(Ok(n)) if n > 0 => n,
            _ => return,
        };
        request.extend_from_slice(&chunk[..read]);
    };
    if header_end > MAX_HTTP_HEADER_BYTES {
        let _ = stream
            .write_all(b"HTTP/1.1 413 Payload Too Large\r\nConnection: close\r\n\r\n")
            .await;
        return;
    }
    let headers = String::from_utf8_lossy(&request[..header_end]).into_owned();
    let mut parts = headers.lines().next().unwrap_or("").split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_path = parts.next().unwrap_or("/");
    let (path, query) = match raw_path.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (raw_path, None),
    };
    let is_head = method == "HEAD";
    let transfer_encoding_chunked = headers.lines().skip(1).any(|line| {
        let Some((name, value)) = line.split_once(':') else {
            return false;
        };
        name.trim().eq_ignore_ascii_case("transfer-encoding")
            && value
                .split(',')
                .any(|encoding| encoding.trim().eq_ignore_ascii_case("chunked"))
    });
    if transfer_encoding_chunked {
        let response =
            b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\nContent-Length: 0\r\n\r\n";
        let _ = stream.write_all(response).await;
        return;
    }

    let content_length = if matches!(method, "GET" | "HEAD") {
        0
    } else {
        headers
            .lines()
            .skip(1)
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                if name.trim().eq_ignore_ascii_case("content-length") {
                    value.trim().parse::<usize>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0)
    };
    if content_length > MAX_RPC_TX_BODY_BYTES {
        let _ = stream
            .write_all(b"HTTP/1.1 413 Payload Too Large\r\nConnection: close\r\n\r\n")
            .await;
        return;
    }

    let required_len = header_end.saturating_add(content_length);
    while request.len() < required_len {
        let remaining = required_len - request.len();
        let mut chunk = vec![0u8; remaining.min(8192)];
        let read = match tokio::time::timeout(Duration::from_secs(2), stream.read(&mut chunk)).await
        {
            Ok(Ok(n)) if n > 0 => n,
            _ => return,
        };
        request.extend_from_slice(&chunk[..read]);
    }
    let request_body = &request[header_end..required_len];

    let (status_code, content_type, body) = if method == "POST" && path == "/api/v1/transactions" {
        match serde_json::from_slice::<kyrax_core::SignedTransaction>(request_body) {
            Ok(tx) => {
                let mut guard = runtime.lock().await;
                match guard.mempool.insert(tx.clone()) {
                    Ok(hash) => match bincode::DefaultOptions::new()
                        .with_fixint_encoding()
                        .with_limit(DEFAULT_MAX_TX_BYTES as u64)
                        .serialize(&tx)
                    {
                        Ok(encoded) => {
                            guard.broadcast(NetworkMessage::TransactionPayload(encoded));
                            (
                                "202 Accepted",
                                "application/json",
                                serde_json::json!({
                                    "accepted": true,
                                    "tx_hash": hash.to_string(),
                                })
                                .to_string(),
                            )
                        }
                        Err(_) => (
                            "500 Internal Server Error",
                            "application/json",
                            serde_json::json!({
                                "error": "transaction encoding failed",
                            })
                            .to_string(),
                        ),
                    },
                    Err(_) => (
                        "400 Bad Request",
                        "application/json",
                        serde_json::json!({"error": "transaction rejected"}).to_string(),
                    ),
                }
            }
            Err(_) => (
                "400 Bad Request",
                "application/json",
                serde_json::json!({"error": "invalid transaction JSON"}).to_string(),
            ),
        }
    } else if !matches!(method, "GET" | "HEAD") {
        (
            "405 Method Not Allowed",
            "application/json",
            "{\"error\":\"method not allowed\"}".to_string(),
        )
    } else if metrics_only || path == "/metrics" {
        let guard = runtime.lock().await;
        (
            "200 OK",
            "text/plain; version=0.0.4",
            guard.prometheus_snapshot(),
        )
    } else if path == "/health" {
        let guard = runtime.lock().await;
        let (http_status, health) = guard.health_snapshot();
        let payload = serde_json::to_string_pretty(&health).unwrap_or_else(|_| "{}".to_string());
        (http_status, "application/json", payload)
    } else if path == "/" || path == "/status" {
        let guard = runtime.lock().await;
        let payload = serde_json::to_string_pretty(&guard.status_snapshot())
            .unwrap_or_else(|_| "{}".to_string());
        ("200 OK", "application/json", payload)
    } else if path == "/api/v1/mempool" {
        let guard = runtime.lock().await;
        let tx_hashes: Vec<String> = guard
            .mempool
            .select_for_block(64)
            .into_iter()
            .filter_map(|tx| tx.tx_hash().ok())
            .map(|hash| hash.to_string())
            .collect();
        let payload = serde_json::json!({
            "count": guard.mempool.len(),
            "total_bytes": guard.mempool.total_bytes(),
            "tx_hashes": tx_hashes,
        });
        (
            "200 OK",
            "application/json",
            serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_string()),
        )
    } else if let Some(encoded_address) = path.strip_prefix("/api/v1/accounts/") {
        match parse_rpc_address(encoded_address) {
            Some(address) => {
                let guard = runtime.lock().await;
                let account = guard
                    .exec_state
                    .accounts
                    .get(&address)
                    .cloned()
                    .unwrap_or_default();
                let payload = serde_json::json!({
                    "address": address.to_string(),
                    "balance": account.balance.to_string(),
                    "nonce": account.nonce,
                });
                (
                    "200 OK",
                    "application/json",
                    serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_string()),
                )
            }
            None => (
                "400 Bad Request",
                "application/json",
                serde_json::json!({"error":"invalid account address"}).to_string(),
            ),
        }
    } else if path == "/api/v1/blocks" {
        let (limit, offset) = parse_blocks_pagination(query);
        let guard = runtime.lock().await;
        let blocks: Vec<RpcBlockSummary> = guard
            .finalized_blocks
            .values()
            .rev()
            .skip(offset)
            .take(limit)
            .map(block_summary)
            .collect();
        let payload = serde_json::to_string_pretty(&blocks).unwrap_or_else(|_| "[]".to_string());
        ("200 OK", "application/json", payload)
    } else if path == "/api/v1/validators" {
        let guard = runtime.lock().await;
        let self_addr = guard.validator.address().to_string();
        let vals: Vec<RpcValidatorEntry> = if guard.genesis_validators.is_empty() {
            vec![RpcValidatorEntry {
                id: guard.config.node_id.clone(),
                address: self_addr,
                voting_power: 1,
                active: true,
                is_self: true,
                consensus_status: CONSENSUS_MATURITY_STATUS.to_string(),
            }]
        } else {
            guard
                .genesis_validators
                .iter()
                .map(|v| RpcValidatorEntry {
                    id: v.id.clone(),
                    address: v.address.clone(),
                    voting_power: v.voting_power,
                    active: true,
                    is_self: v.address == self_addr,
                    consensus_status: CONSENSUS_MATURITY_STATUS.to_string(),
                })
                .collect()
        };
        let payload = serde_json::to_string_pretty(&vals).unwrap_or_else(|_| "[]".to_string());
        ("200 OK", "application/json", payload)
    } else if path == "/api/v1/peers" {
        let guard = runtime.lock().await;
        let peers: Vec<RpcPeerEntry> = guard
            .peers
            .keys()
            .map(|pid| RpcPeerEntry {
                peer_id: pid.0.clone(),
                listen_addr: guard.peer_listen_addrs.get(pid).cloned(),
            })
            .collect();
        let resp = RpcPeersResponse {
            node_id: guard.config.node_id.clone(),
            peer_id: guard.p2p_identity.peer_id.0.clone(),
            p2p_listen_addr: guard.p2p_listen_addr.to_string(),
            connected_peers: peers.len(),
            peers,
            known_peer_addrs: guard.known_addrs.iter().cloned().collect(),
        };
        let payload = serde_json::to_string_pretty(&resp).unwrap_or_else(|_| "{}".to_string());
        ("200 OK", "application/json", payload)
    } else if let Some(h_str) = path
        .strip_prefix("/block/")
        .or_else(|| path.strip_prefix("/api/v1/blocks/"))
    {
        if let Ok(h) = h_str.parse::<BlockHeight>() {
            let guard = runtime.lock().await;
            if let Some(rec) = guard.finalized_blocks.get(&h) {
                let summary = block_summary(rec);
                let payload =
                    serde_json::to_string_pretty(&summary).unwrap_or_else(|_| "{}".to_string());
                ("200 OK", "application/json", payload)
            } else {
                (
                    "404 Not Found",
                    "application/json",
                    "{\"error\":\"block not finalized\"}".to_string(),
                )
            }
        } else {
            (
                "400 Bad Request",
                "application/json",
                "{\"error\":\"invalid block height\"}".to_string(),
            )
        }
    } else {
        (
            "404 Not Found",
            "application/json",
            "{\"error\":\"not found\"}".to_string(),
        )
    };

    let content_len = body.len();
    let header = format!(
        "HTTP/1.1 {status_code}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {content_len}\r\n\
         Connection: close\r\n\r\n"
    );
    let _ = stream.write_all(header.as_bytes()).await;
    if !is_head {
        let _ = stream.write_all(body.as_bytes()).await;
    }
    let _ = stream.flush().await;
}

/// Runs the real multi-process KYRAX node daemon (Noise XX P2P, peer discovery,
/// BFT consensus voting/sync, and live JSON RPC / Prometheus metrics).
pub async fn run_node_daemon(config: NodeConfig, serve_metrics: bool) -> Result<(), NodeError> {
    let mut cfg = config;
    if cfg.validator_mode == crate::ValidatorRunMode::PersistentDevnet && cfg.key_file.is_none() {
        if let Some(dir) = &cfg.data_dir {
            cfg.key_file = Some(dir.join(DEFAULT_VALIDATOR_KEY_FILE));
        }
    }

    // Parse and validate genesis before bootstrap can restore any persisted validator state.
    let genesis_config = match &cfg.genesis_file {
        Some(path) => {
            let genesis = GenesisConfig::load_from_file(path)?;
            if genesis.chain_id != cfg.chain_id.as_str() {
                return Err(NodeError::InvalidGenesis(format!(
                    "genesis chain_id '{}' does not match node chain_id '{}'",
                    genesis.chain_id,
                    cfg.chain_id.as_str()
                )));
            }
            Some(genesis)
        }
        None => None,
    };
    let genesis_hash = genesis_config
        .as_ref()
        .map(GenesisConfig::canonical_genesis_hash)
        .transpose()?;
    let (store, validator) = crate::bootstrap_node_with_genesis_identity(
        &cfg,
        None,
        None,
        genesis_hash.as_deref(),
        true,
    )?;
    let data_dir = cfg.data_dir.as_ref().ok_or(NodeError::MissingDataDir)?;
    let p2p_identity = load_or_create_p2p_identity(&data_dir.join(DEFAULT_P2P_KEY_FILE))?;
    info!(
        node_id = %cfg.node_id,
        peer_id = %p2p_identity.peer_id.0,
        validator_address = %validator.address(),
        p2p_bind = %cfg.p2p_bind,
        rpc_bind = %cfg.rpc_bind,
        metrics_bind = ?cfg.metrics_bind,
        "Startup stage 1/5: node identities and storage initialized."
    );

    let (model, genesis_validators, genesis_target_block_time_ms, genesis_hash) =
        match genesis_config {
            Some(genesis) => {
                let vals = genesis.validators.clone();
                let block_time_ms = genesis.target_block_time_ms;
                if block_time_ms != cfg.block_interval_ms {
                    warn!(
                        node_id = %cfg.node_id,
                        genesis_target_block_time_ms = block_time_ms,
                        configured_block_interval_ms = cfg.block_interval_ms,
                        "Genesis target_block_time_ms differs from KYRAX_BLOCK_INTERVAL_MS."
                    );
                }
                (
                    Some(genesis.to_quorum_model()?),
                    vals,
                    Some(block_time_ms),
                    genesis_hash,
                )
            }
            None => (None, Vec::new(), None, None),
        };

    let finalized_height = store
        .get_latest_height()
        .map_err(|e| NodeError::StorageError(e.to_string()))?
        .unwrap_or(0);
    let finalized_blocks =
        load_finalized_blocks(&store, finalized_height, &cfg.chain_id, model.as_ref())?;

    let restored_hstate = ValidatorNode::load_height_state(&store)
        .map_err(|e| NodeError::ValidatorInitError(e.to_string()))?;
    let next_height = finalized_height
        .checked_add(1)
        .ok_or_else(|| NodeError::RuntimeError("finalized height overflow".into()))?;
    let hstate = match restored_hstate {
        Some(hs) => {
            // A persisted safety snapshot is authoritative: never silently discard it.
            if hs.chain_id != cfg.chain_id
                || hs.round_state.chain_id != cfg.chain_id
                || hs.height != next_height
                || hs.round_state.height != next_height
                || hs.round_state.round != hs.current_round
                || hs.finalized_hash.is_some()
            {
                return Err(NodeError::ValidatorInitError(format!(
                    "persisted consensus height state is inconsistent for chain '{}' height {}",
                    cfg.chain_id.as_str(),
                    next_height
                )));
            }
            if let Some(model) = &model {
                hs.validate_persisted(model).map_err(|e| {
                    NodeError::ValidatorInitError(format!(
                        "persisted consensus height state failed safety validation: {e}"
                    ))
                })?;
            }
            hs
        }
        None => {
            // A signing watermark without its corresponding height snapshot is not
            // sufficient to reconstruct a validator's lock/QC state.
            let watermark = validator.watermark();
            if watermark.last_height >= next_height && watermark.last_phase.is_some() {
                return Err(NodeError::ValidatorInitError(format!(
                    "missing consensus height state for height {} (watermark at height {})",
                    next_height, watermark.last_height
                )));
            }
            HeightConsensusState::new(cfg.chain_id.clone(), next_height)
        }
    };
    let prev_finalized_hash = finalized_blocks
        .get(&finalized_height)
        .map(|r| r.block_hash)
        .unwrap_or(Hash256::ZERO);
    let verified_headers = load_verified_headers(
        &store,
        next_height,
        prev_finalized_hash,
        hstate.current_round,
        hstate.locked_hash,
        &cfg.chain_id,
        model.as_ref(),
    )?;
    info!(
        node_id = %cfg.node_id,
        finalized_height,
        next_height,
        current_round = hstate.current_round,
        restored_headers = verified_headers.len(),
        "Startup stage 2/5: persisted state and verified headers loaded."
    );

    let mut transport_cfg = TransportConfig::devnet_default(cfg.chain_id.clone());
    transport_cfg.best_height = finalized_height;
    transport_cfg.rate_limit = RateLimitPolicy {
        max_messages_per_sec: 1000,
        max_payload_bytes: 2 * 1024 * 1024,
        max_inbound_peers: 64,
    };

    let p2p_listener = NoiseTcpListener::bind(
        &cfg.p2p_bind,
        p2p_identity.private.clone(),
        transport_cfg.clone(),
    )
    .await
    .map_err(|e| NodeError::RuntimeError(format!("P2P bind failed on '{}': {e}", cfg.p2p_bind)))?;
    let p2p_listen_addr = p2p_listener
        .local_addr()
        .map_err(|e| NodeError::RuntimeError(e.to_string()))?;
    info!(
        node_id = %cfg.node_id,
        p2p_listen = %p2p_listen_addr,
        "Startup stage 3/5: P2P Noise XX listener bound."
    );

    let rpc_listener = TcpListener::bind(&cfg.rpc_bind).await.map_err(|e| {
        NodeError::RuntimeError(format!("RPC bind failed on '{}': {e}", cfg.rpc_bind))
    })?;
    let rpc_listen_addr = rpc_listener
        .local_addr()
        .map_err(|e| NodeError::RuntimeError(e.to_string()))?;

    let metrics_listener = if serve_metrics {
        if let Some(bind) = &cfg.metrics_bind {
            Some(
                TcpListener::bind(bind)
                    .await
                    .map_err(|e| NodeError::RuntimeError(format!("metrics bind failed: {e}")))?,
            )
        } else {
            None
        }
    } else {
        None
    };
    info!(
        node_id = %cfg.node_id,
        rpc_listen = %rpc_listen_addr,
        metrics_bind = ?cfg.metrics_bind,
        metrics_bound = metrics_listener.is_some(),
        "Startup stage 4/5: RPC and metrics listeners bound."
    );

    let mut known_addrs = BTreeSet::new();
    let self_adv = effective_p2p_advertise_addr(&cfg, p2p_listen_addr);
    for peer in &cfg.bootstrap_peers {
        let trimmed = peer.trim();
        if known_addrs.len() >= MAX_KNOWN_PEER_ADDRS {
            break;
        }
        if crate::is_valid_peer_addr(trimmed)
            && trimmed != p2p_listen_addr.to_string()
            && self_adv.as_deref() != Some(trimmed)
        {
            known_addrs.insert(trimmed.to_string());
        }
    }

    let now = now_ms();
    let wm = validator.watermark();
    info!(
        node_id = %cfg.node_id,
        network = %cfg.network,
        chain_id = %cfg.chain_id.as_str(),
        p2p_listen = %p2p_listen_addr,
        rpc_listen = %rpc_listen_addr,
        metrics_bound = metrics_listener.is_some(),
        bootstrap_known = ?known_addrs,
        peer_id = %p2p_identity.peer_id.0,
        validator_address = %validator.address(),
        key_backend = ?validator.key_backend_kind(),
        watermark_height = wm.last_height,
        watermark_round = wm.last_round,
        restored_finalized_height = finalized_height,
        restored_round = hstate.current_round,
        restored_headers = verified_headers.len(),
        consensus_active = model.is_some(),
        consensus_status = %CONSENSUS_MATURITY_STATUS,
        "Startup stage 5/5: KYRAX real P2P node daemon started."
    );

    let rate_limiter = Arc::new(StdMutex::new(PeerRateLimiter::new(
        transport_cfg.rate_limit.clone(),
    )));

    let runtime = Arc::new(AsyncMutex::new(NodeRuntime {
        config: cfg.clone(),
        mempool: TransactionPool::new(MempoolConfig::new(cfg.chain_id.clone())),
        exec_state: DeterministicState::with_chain_id(cfg.chain_id.clone()),
        verified_block_bodies: BTreeMap::new(),
        p2p_identity: p2p_identity.clone(),
        p2p_listen_addr,
        rpc_listen_addr,
        store,
        validator,
        model,
        genesis_validators,
        genesis_target_block_time_ms,
        genesis_hash,
        hstate,
        finalized_height,
        finalized_blocks,
        last_finalized_at_ms: now,
        timeout_driver: RoundTimeoutDriver::new(cfg.round_timeout_ms, 4, now),
        future_buf: FutureMessageBuffer::new(4, 8, 256, 32),
        proposed_rounds: BTreeSet::new(),
        signed_phases: BTreeSet::new(),
        active_proposals: BTreeMap::new(),
        verified_headers,
        active_votes: BTreeMap::new(),
        view_change_pool: BTreeMap::new(),
        sent_view_changes: BTreeSet::new(),
        sent_new_views: BTreeSet::new(),
        active_new_views: BTreeMap::new(),
        peers: BTreeMap::new(),
        known_addrs,
        dialing_addrs: BTreeSet::new(),
        peer_listen_addrs: BTreeMap::new(),
        next_conn_id: 1,
        view_changes_total: 0,
        rejected_stale_messages: 0,
        rejected_invalid_messages: 0,
        latest_own_signed_vote: None,
        halted_reason: None,
    }));

    let (event_tx, mut event_rx) = mpsc::channel::<InboundEvent>(MAX_INBOUND_EVENT_QUEUE);

    // 1. RPC HTTP server task
    {
        let rt = Arc::clone(&runtime);
        let rpc_sem = Arc::new(Semaphore::new(MAX_CONCURRENT_RPC_CONNS));
        let rpc_limiter = Arc::new(StdMutex::new(HttpRateLimiter::new()));
        tokio::spawn(async move {
            loop {
                match rpc_listener.accept().await {
                    Ok((stream, addr)) => {
                        let Ok(permit) = Arc::clone(&rpc_sem).try_acquire_owned() else {
                            continue;
                        };
                        let rt_req = Arc::clone(&rt);
                        let lim_req = Arc::clone(&rpc_limiter);
                        tokio::spawn(async move {
                            let _permit = permit;
                            handle_http_request(stream, addr.ip(), rt_req, lim_req, false).await;
                        });
                    }
                    Err(err) => {
                        warn!(error = %err, "RPC accept error.");
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
        });
    }

    // 2. Optional dedicated Prometheus /metrics server task
    if let Some(m_listener) = metrics_listener {
        let rt = Arc::clone(&runtime);
        let metrics_sem = Arc::new(Semaphore::new(MAX_CONCURRENT_RPC_CONNS));
        let metrics_limiter = Arc::new(StdMutex::new(HttpRateLimiter::new()));
        tokio::spawn(async move {
            loop {
                match m_listener.accept().await {
                    Ok((stream, addr)) => {
                        let Ok(permit) = Arc::clone(&metrics_sem).try_acquire_owned() else {
                            continue;
                        };
                        let rt_req = Arc::clone(&rt);
                        let lim_req = Arc::clone(&metrics_limiter);
                        tokio::spawn(async move {
                            let _permit = permit;
                            handle_http_request(stream, addr.ip(), rt_req, lim_req, true).await;
                        });
                    }
                    Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
                }
            }
        });
    }

    // 3. Noise XX TCP inbound listener task
    {
        let rt = Arc::clone(&runtime);
        let ev_tx = event_tx.clone();
        let rl = Arc::clone(&rate_limiter);
        let local_peer = p2p_identity.peer_id.clone();
        let listener = Arc::new(p2p_listener);
        let handshake_sem = Arc::new(Semaphore::new(MAX_CONCURRENT_HANDSHAKES));
        tokio::spawn(async move {
            loop {
                match listener.accept_raw().await {
                    Ok((stream, peer_addr)) => {
                        let Ok(permit) = Arc::clone(&handshake_sem).try_acquire_owned() else {
                            let ev = InboundEvent::RejectedInbound { is_stale: false };
                            let _ = ev_tx.try_send(ev);
                            continue;
                        };
                        let listener_hs = Arc::clone(&listener);
                        let rt_hs = Arc::clone(&rt);
                        let ev_tx_hs = ev_tx.clone();
                        let rl_hs = Arc::clone(&rl);
                        let local_peer_hs = local_peer.clone();
                        tokio::spawn(async move {
                            let _permit = permit;
                            match listener_hs.complete_handshake(stream, peer_addr).await {
                                Ok(conn) => {
                                    let mut guard = rt_hs.lock().await;
                                    let cap = guard.config.bootstrap_peers.len().max(64);
                                    if guard.peers.len() >= cap {
                                        return;
                                    }
                                    if conn.peer_id() == &local_peer_hs {
                                        return;
                                    }
                                    let conn_id = guard.next_conn_id;
                                    guard.next_conn_id += 1;
                                    drop(guard);
                                    spawn_peer_connection_tasks(
                                        conn, true, rl_hs, ev_tx_hs, conn_id,
                                    );
                                }
                                Err(err) => {
                                    debug!(
                                        error = %err,
                                        "Inbound Noise TCP accept rejected or failed."
                                    );
                                    let ev = InboundEvent::RejectedInbound { is_stale: false };
                                    let _ = ev_tx_hs.try_send(ev);
                                }
                            }
                        });
                    }
                    Err(err) => {
                        debug!(error = %err, "Inbound TCP accept failed.");
                        let ev = InboundEvent::RejectedInbound { is_stale: false };
                        let _ = ev_tx.try_send(ev);
                    }
                }
            }
        });
    }

    // 4. Outbound peer discovery & reconnect dialer loop
    {
        let rt = Arc::clone(&runtime);
        let ev_tx = event_tx.clone();
        let rl = Arc::clone(&rate_limiter);
        let priv_key = p2p_identity.private.clone();
        let local_peer = p2p_identity.peer_id.clone();
        let dial_cfg = transport_cfg.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(200));
            loop {
                interval.tick().await;
                let targets: Vec<String> = {
                    let mut guard = rt.lock().await;
                    if guard.halted_reason.is_some() {
                        break;
                    }
                    let connected_addrs: BTreeSet<String> = guard
                        .peers
                        .keys()
                        .filter_map(|pid| guard.peer_listen_addrs.get(pid).cloned())
                        .collect();
                    let mut candidates = Vec::new();
                    let known: Vec<String> = guard.known_addrs.iter().cloned().collect();
                    for addr in known {
                        if !guard.is_self_p2p_addr(&addr)
                            && !connected_addrs.contains(&addr)
                            && !guard.dialing_addrs.contains(&addr)
                        {
                            guard.dialing_addrs.insert(addr.clone());
                            candidates.push(addr);
                        }
                    }
                    candidates
                };

                for addr_str in targets {
                    let rt_dial = Arc::clone(&rt);
                    let ev_tx_dial = ev_tx.clone();
                    let rl_dial = Arc::clone(&rl);
                    let priv_dial = priv_key.clone();
                    let local_p = local_peer.clone();
                    let mut cfg_d = dial_cfg.clone();
                    tokio::spawn(async move {
                        let resolved = tokio::net::lookup_host(&addr_str)
                            .await
                            .ok()
                            .and_then(|mut it| it.next());
                        if let Some(sock) = resolved {
                            cfg_d.best_height = rt_dial.lock().await.finalized_height;
                            match dial_noise_tcp(sock, &priv_dial, cfg_d).await {
                                Ok(conn) => {
                                    let mut guard = rt_dial.lock().await;
                                    guard.dialing_addrs.remove(&addr_str);
                                    if conn.peer_id() != &local_p {
                                        guard
                                            .peer_listen_addrs
                                            .insert(conn.peer_id().clone(), addr_str.clone());
                                        let already = guard.peers.contains_key(conn.peer_id());
                                        if !already || local_p < *conn.peer_id() {
                                            let conn_id = guard.next_conn_id;
                                            guard.next_conn_id += 1;
                                            debug!(
                                                local_peer = %local_p.0,
                                                remote_peer = %conn.peer_id().0,
                                                target = %addr_str,
                                                conn_id,
                                                already,
                                                "Outbound Noise XX dial accepted."
                                            );
                                            drop(guard);
                                            spawn_peer_connection_tasks(
                                                conn, false, rl_dial, ev_tx_dial, conn_id,
                                            );
                                            return;
                                        }
                                        debug!(
                                            local_peer = %local_p.0,
                                            remote_peer = %conn.peer_id().0,
                                            target = %addr_str,
                                            "Outbound Noise XX dial skipped due to tie-break."
                                        );
                                    }
                                }
                                Err(err) => {
                                    debug!(
                                        local_peer = %local_p.0,
                                        target = %addr_str,
                                        error = %err,
                                        "Outbound Noise XX dial failed; will retry."
                                    );
                                }
                            }
                        } else {
                            debug!(
                                local_peer = %local_p.0,
                                target = %addr_str,
                                "DNS/socket lookup failed for peer target."
                            );
                        }
                        rt_dial.lock().await.dialing_addrs.remove(&addr_str);
                    });
                }
            }
        });
    }

    // 5. Main consensus & inbound event loop
    let mut consensus_tick = tokio::time::interval(Duration::from_millis(50));
    let mut last_rate_limit_prune_ms = now;
    loop {
        tokio::select! {
            Some(ev) = event_rx.recv() => {
                let mut guard = runtime.lock().await;
                match ev {
                    InboundEvent::PeerConnected { peer_id, conn_id, is_inbound, writer_tx } => {
                        let replace = match guard.peers.get(&peer_id) {
                            None => true,
                            Some(_) => {
                                if is_inbound {
                                    guard.p2p_identity.peer_id > peer_id
                                } else {
                                    guard.p2p_identity.peer_id < peer_id
                                }
                            }
                        };
                        debug!(
                            node_id = %guard.config.node_id,
                            remote_peer = %peer_id.0,
                            conn_id,
                            is_inbound,
                            replace,
                            "Processed PeerConnected event."
                        );
                        if replace {
                            guard.peers.insert(
                                peer_id.clone(),
                                PeerHandle {
                                    conn_id,
                                    tx: writer_tx.clone(),
                                },
                            );
                            if let Some(adv_addr) =
                                effective_p2p_advertise_addr(&guard.config, guard.p2p_listen_addr)
                            {
                                let _ = writer_tx.try_send(NetworkMessage::PeerAnnounce {
                                    listen_addr: adv_addr,
                                    peer_id: guard.p2p_identity.peer_id.clone(),
                                });
                            }
                            // Never sync or replay consensus state after a safety-critical halt.
                            if guard.halted_reason.is_some() {
                                continue;
                            }
                            let list: Vec<String> = guard.known_addrs.iter().cloned().collect();
                            if !list.is_empty() {
                                let _ = writer_tx.try_send(NetworkMessage::PeerList(list));
                            }
                            let _ = writer_tx.try_send(NetworkMessage::SyncRequest {
                                from_height: guard.finalized_height.saturating_add(1),
                                max_blocks: 32,
                            });
                            // Share current height NewView/ViewChange/proposal/votes with new peer
                            let cur_h = guard.hstate.height;
                            let cur_r = guard.hstate.current_round;
                            if let Some(nv) =
                                guard.active_new_views.get(&(cur_h, cur_r)).cloned()
                            {
                                let _ = writer_tx.try_send(NetworkMessage::NewView(nv));
                            }
                            let vcs_to_share: Vec<SignedViewChange> = guard
                                .view_change_pool
                                .iter()
                                .filter(|((h, r), _)| *h == cur_h && *r > cur_r)
                                .flat_map(|(_, map)| map.values().cloned())
                                .collect();
                            for vc in vcs_to_share {
                                let _ = writer_tx.try_send(NetworkMessage::ViewChange(vc));
                            }
                            if let Some((prop, header)) =
                                guard.active_proposals.get(&(cur_h, cur_r)).cloned()
                            {
                                let _ = writer_tx.try_send(NetworkMessage::BlockProposal {
                                    proposal: prop,
                                    prev_block_hash: header.prev_block_hash,
                                    header_round: header.header_round,
                                    header_proposer: header.header_proposer,
                                });
                            }
                            for phase in [
                                VotePhase::Prepare,
                                VotePhase::PreCommit,
                                VotePhase::Commit,
                            ] {
                                if let Some(v) =
                                    guard.active_votes.get(&(cur_h, cur_r, phase)).cloned()
                                {
                                    let _ = writer_tx.try_send(NetworkMessage::ConsensusVote(v));
                                }
                            }
                        }
                    }
                    InboundEvent::PeerDisconnected { peer_id, conn_id } => {
                        let should_remove = guard
                            .peers
                            .get(&peer_id)
                            .is_some_and(|h| h.conn_id == conn_id);
                        debug!(
                            node_id = %guard.config.node_id,
                            remote_peer = %peer_id.0,
                            conn_id,
                            should_remove,
                            "Processed PeerDisconnected event."
                        );
                        if should_remove {
                            guard.peers.remove(&peer_id);
                        }
                    }
                    InboundEvent::Message { from_peer, msg } => {
                        guard.handle_network_message(from_peer, *msg);
                        guard.progress_consensus();
                    }
                    InboundEvent::RejectedInbound { is_stale } => {
                        if is_stale {
                            guard.rejected_stale_messages += 1;
                        } else {
                            guard.rejected_invalid_messages += 1;
                        }
                    }
                }
            }
            _ = consensus_tick.tick() => {
                let tick_ms = now_ms();
                let elapsed = tick_ms.saturating_sub(last_rate_limit_prune_ms);
                if elapsed >= RATE_LIMIT_PRUNE_INTERVAL_MS {
                    last_rate_limit_prune_ms = tick_ms;
                    prune_rate_limiter_windows(&rate_limiter, tick_ms / 1_000);
                }
                let mut guard = runtime.lock().await;
                guard.progress_consensus();
            }
        }
    }
}

#[cfg(test)]
mod daemon_tests {
    use super::*;
    use kyrax_consensus::{ConsensusVote, QuorumModel, SignedConsensusVote, ValidatorInfo};
    use kyrax_cryptography::KeyPair;
    use kyrax_storage::{InMemoryStorage, StorageError};

    struct FailingStorage {
        inner: InMemoryStorage,
    }

    impl StorageBackend for FailingStorage {
        fn get(&self, ns: StorageNamespace, key: &[u8]) -> Result<Option<Vec<u8>>, StorageError> {
            self.inner.get(ns, key)
        }

        fn apply_batch(&mut self, _ops: Vec<BatchOp>) -> Result<(), StorageError> {
            Err(StorageError::Io(
                "deterministic injected persistence failure".into(),
            ))
        }
    }

    fn sample_genesis_config() -> GenesisConfig {
        GenesisConfig {
            chain_id: "kyrax-aud006-test".to_string(),
            target_block_time_ms: 250,
            validators: (1..=4)
                .map(|i| GenesisValidator {
                    id: format!("validator-{i}"),
                    address: format!("kyx1_{}", format!("{i:02x}").repeat(32)),
                    voting_power: 100,
                })
                .collect(),
        }
    }

    fn genesis_test_store_path(label: &str) -> std::path::PathBuf {
        std::env::temp_dir()
            .join(format!(
                "kyrax_genesis_identity_{label}_{}_{}",
                std::process::id(),
                now_ms()
            ))
            .join("node_state.stg")
    }

    #[test]
    fn genesis_identity_accepts_same_genesis_restart_and_rejects_g02_g03_g04_changes() {
        let path = genesis_test_store_path("restart");
        let genesis = sample_genesis_config();
        let original_hash = genesis.canonical_genesis_hash().unwrap();

        {
            let mut store = AtomicFileStorage::open(&path).unwrap();
            ensure_genesis_identity(&mut store, Some(&original_hash)).unwrap();
        }

        {
            let mut reopened = AtomicFileStorage::open(&path).unwrap();
            ensure_genesis_identity(&mut reopened, Some(&original_hash)).unwrap();

            let mut changed_power = genesis.clone();
            changed_power.validators[0].voting_power += 1;
            let changed_power_hash = changed_power.canonical_genesis_hash().unwrap();
            assert_ne!(original_hash, changed_power_hash);
            assert!(matches!(
                ensure_genesis_identity(&mut reopened, Some(&changed_power_hash)),
                Err(NodeError::InvalidGenesis(_))
            ));

            let mut changed_address = genesis.clone();
            changed_address.validators[0].address = format!("kyx1_{}", "ff".repeat(32));
            let changed_address_hash = changed_address.canonical_genesis_hash().unwrap();
            assert_ne!(original_hash, changed_address_hash);
            assert!(matches!(
                ensure_genesis_identity(&mut reopened, Some(&changed_address_hash)),
                Err(NodeError::InvalidGenesis(_))
            ));

            let mut changed_block_time = genesis.clone();
            changed_block_time.target_block_time_ms += 1;
            let changed_block_time_hash = changed_block_time.canonical_genesis_hash().unwrap();
            assert_ne!(original_hash, changed_block_time_hash);
            assert!(matches!(
                ensure_genesis_identity(&mut reopened, Some(&changed_block_time_hash)),
                Err(NodeError::InvalidGenesis(_))
            ));
        }

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn genesis_identity_rejects_nonempty_legacy_store_without_pin() {
        let path = genesis_test_store_path("legacy");
        let mut store = AtomicFileStorage::open(&path).unwrap();
        store
            .apply_batch(vec![BatchOp::Put {
                namespace: StorageNamespace::Metadata,
                key: b"meta:legacy_record".to_vec(),
                value: b"existing-state".to_vec(),
            }])
            .unwrap();

        let hash = sample_genesis_config().canonical_genesis_hash().unwrap();
        assert!(matches!(
            ensure_genesis_identity(&mut store, Some(&hash)),
            Err(NodeError::InvalidGenesis(_))
        ));

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn genesis_identity_rejects_removing_configured_genesis_file() {
        let path = genesis_test_store_path("missing_file");
        let mut store = AtomicFileStorage::open(&path).unwrap();
        let hash = sample_genesis_config().canonical_genesis_hash().unwrap();
        ensure_genesis_identity(&mut store, Some(&hash)).unwrap();

        assert!(matches!(
            ensure_genesis_identity(&mut store, None),
            Err(NodeError::InvalidGenesis(_))
        ));

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn staged_vote_is_not_installed_when_snapshot_persistence_fails() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let kp = KeyPair::generate();
        let model = QuorumModel::new(vec![ValidatorInfo {
            address: kp.public_key().derive_address(),
            voting_power: 100,
            active: true,
        }])
        .unwrap();
        let block_hash = Hash256::from_bytes([0x41; 32]);
        let vote = SignedConsensusVote::sign_with(
            ConsensusVote {
                chain_id: chain_id.clone(),
                height: 1,
                round: 0,
                phase: VotePhase::Prepare,
                block_hash,
                voter: kp.public_key().derive_address(),
            },
            &kp,
        )
        .unwrap();

        let original = HeightConsensusState::new(chain_id, 1);
        let mut staged = original.clone();
        staged.record_vote(&model, vote).unwrap();
        assert!(staged.locked_hash == Some(block_hash));
        assert!(original.locked_hash.is_none());

        let mut storage = FailingStorage {
            inner: InMemoryStorage::default(),
        };
        assert!(matches!(
            ValidatorNode::save_height_state(&mut storage, &staged),
            Err(ValidatorError::PersistenceError(_))
        ));
    }

    #[test]
    fn finalization_and_next_height_snapshot_share_failure_boundary() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let record = FinalizedBlockRecord {
            height: 1,
            prev_block_hash: Hash256::ZERO,
            round: 0,
            header_round: 0,
            proposer: Address::from_bytes([0x11; 32]),
            block_hash: Hash256::from_bytes([0x42; 32]),
            commit_qc: QuorumCertificate {
                chain_id: chain_id.clone(),
                height: 1,
                round: 0,
                phase: VotePhase::Commit,
                block_hash: Hash256::from_bytes([0x42; 32]),
                votes: Vec::new(),
            },
        };
        let next = HeightConsensusState::new(chain_id, 2);
        let mut storage = FailingStorage {
            inner: InMemoryStorage::default(),
        };

        assert!(save_finalized_block_with_watermark(&mut storage, &record, &next, None).is_err());
        assert!(storage
            .get(StorageNamespace::Metadata, kyrax_storage::LATEST_HEIGHT_KEY)
            .unwrap()
            .is_none());
    }

    #[test]
    fn finalized_records_require_validator_model_before_any_record_is_loaded() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let store = InMemoryStorage::default();

        assert!(matches!(
            load_finalized_blocks(&store, 1, &chain_id, None),
            Err(NodeError::StorageError(message))
                if message.contains("without a validator model")
        ));
    }

    #[test]
    fn empty_chain_can_start_without_validator_model() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let store = InMemoryStorage::default();

        let loaded = load_finalized_blocks(&store, 0, &chain_id, None).unwrap();
        assert!(loaded.is_empty());
    }

    #[test]
    fn load_finalized_blocks_rejects_state_root_mismatch_and_missing_root() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let kp = KeyPair::generate();
        let proposer = kp.public_key().derive_address();
        let model = QuorumModel::new(vec![ValidatorInfo {
            address: proposer,
            voting_power: 100,
            active: true,
        }])
        .unwrap();
        let block_hash = derive_candidate_block_hash(&chain_id, 1, 0, proposer, Hash256::ZERO);
        let vote = SignedConsensusVote::sign_with(
            ConsensusVote {
                chain_id: chain_id.clone(),
                height: 1,
                round: 0,
                phase: VotePhase::Commit,
                block_hash,
                voter: proposer,
            },
            &kp,
        )
        .unwrap();
        let record = FinalizedBlockRecord {
            height: 1,
            prev_block_hash: Hash256::ZERO,
            round: 0,
            header_round: 0,
            proposer,
            block_hash,
            commit_qc: QuorumCertificate {
                chain_id: chain_id.clone(),
                height: 1,
                round: 0,
                phase: VotePhase::Commit,
                block_hash,
                votes: vec![vote],
            },
        };
        let next = HeightConsensusState::new(chain_id.clone(), 2);
        let mut store = InMemoryStorage::default();
        save_finalized_block_with_watermark(&mut store, &record, &next, None).unwrap();
        assert!(load_finalized_blocks(&store, 1, &chain_id, Some(&model)).is_ok());

        store
            .apply_batch(vec![BatchOp::Put {
                namespace: StorageNamespace::Metadata,
                key: kyrax_storage::LATEST_STATE_ROOT_KEY.to_vec(),
                value: Hash256::from_bytes([0xee; 32]).as_bytes().to_vec(),
            }])
            .unwrap();
        assert!(matches!(
            load_finalized_blocks(&store, 1, &chain_id, Some(&model)),
            Err(NodeError::StorageError(message))
                if message.contains("latest_state_root mismatch")
        ));

        store
            .apply_batch(vec![BatchOp::Delete {
                namespace: StorageNamespace::Metadata,
                key: kyrax_storage::LATEST_STATE_ROOT_KEY.to_vec(),
            }])
            .unwrap();
        assert!(matches!(
            load_finalized_blocks(&store, 1, &chain_id, Some(&model)),
            Err(NodeError::StorageError(message))
                if message.contains("missing latest_state_root")
        ));
    }

    fn build_test_runtime(
        label: &str,
        chain_id: ChainId,
        kp: KeyPair,
        model: Option<QuorumModel>,
        finalized_height: BlockHeight,
    ) -> (NodeRuntime, std::path::PathBuf) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("kyrax_daemon_test_{label}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let store = AtomicFileStorage::open(dir.join("node_state.stg")).unwrap();
        let validator =
            ValidatorNode::from_keypair_and_store(chain_id.clone(), kp, &store).unwrap();
        let p2p_kp = generate_noise_static_keypair().unwrap();
        let p2p_identity = P2pStaticIdentity {
            peer_id: derive_peer_id(&p2p_kp.public),
            private: p2p_kp.private,
            public: p2p_kp.public,
        };
        let mut config = NodeConfig::local_devnet_default("val-1").unwrap();
        config.chain_id = chain_id.clone();
        let runtime = NodeRuntime {
            config,
            mempool: TransactionPool::new(MempoolConfig::new(chain_id.clone())),
            exec_state: DeterministicState::with_chain_id(chain_id.clone()),
            verified_block_bodies: BTreeMap::new(),
            p2p_identity,
            p2p_listen_addr: "127.0.0.1:26656".parse().unwrap(),
            rpc_listen_addr: "127.0.0.1:26657".parse().unwrap(),
            store,
            validator,
            model,
            genesis_validators: Vec::new(),
            genesis_target_block_time_ms: None,
            genesis_hash: None,
            hstate: HeightConsensusState::new(chain_id, finalized_height + 1),
            finalized_height,
            finalized_blocks: BTreeMap::new(),
            last_finalized_at_ms: 0,
            timeout_driver: RoundTimeoutDriver::new(1000, 4, now_ms()),
            future_buf: FutureMessageBuffer::new(2, 4, 16, 4),
            proposed_rounds: BTreeSet::new(),
            signed_phases: BTreeSet::new(),
            active_proposals: BTreeMap::new(),
            verified_headers: BTreeMap::new(),
            active_votes: BTreeMap::new(),
            view_change_pool: BTreeMap::new(),
            sent_view_changes: BTreeSet::new(),
            sent_new_views: BTreeSet::new(),
            active_new_views: BTreeMap::new(),
            peers: BTreeMap::new(),
            known_addrs: BTreeSet::new(),
            dialing_addrs: BTreeSet::new(),
            peer_listen_addrs: BTreeMap::new(),
            next_conn_id: 1,
            view_changes_total: 0,
            rejected_stale_messages: 0,
            rejected_invalid_messages: 0,
            latest_own_signed_vote: None,
            halted_reason: None,
        };
        (runtime, dir)
    }

    #[test]
    fn health_snapshot_returns_503_and_halted_flag_when_runtime_halted() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let (mut runtime, dir) =
            build_test_runtime("health", chain_id, KeyPair::generate(), None, 0);

        let (code_ok, ok_health) = runtime.health_snapshot();
        assert_eq!(code_ok, "200 OK");
        assert!(!ok_health.halted);
        assert_eq!(ok_health.status, "ok");

        runtime.halt_consensus("injected test failure".into());
        let (code_halted, halted_health) = runtime.health_snapshot();
        assert_eq!(code_halted, "503 Service Unavailable");
        assert!(halted_health.halted);
        assert_eq!(halted_health.status, "halted");
        assert_eq!(
            halted_health.halted_reason.as_deref(),
            Some("injected test failure")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_response_stale_and_gap_do_not_halt_runtime() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let kp = KeyPair::generate();
        let proposer = kp.public_key().derive_address();
        let model = QuorumModel::new(vec![ValidatorInfo {
            address: proposer,
            voting_power: 100,
            active: true,
        }])
        .unwrap();
        let h1_hash = derive_candidate_block_hash(&chain_id, 1, 0, proposer, Hash256::ZERO);
        let h1_vote = SignedConsensusVote::sign_with(
            ConsensusVote {
                chain_id: chain_id.clone(),
                height: 1,
                round: 0,
                phase: VotePhase::Commit,
                block_hash: h1_hash,
                voter: proposer,
            },
            &kp,
        )
        .unwrap();
        let h1_qc = QuorumCertificate {
            chain_id: chain_id.clone(),
            height: 1,
            round: 0,
            phase: VotePhase::Commit,
            block_hash: h1_hash,
            votes: vec![h1_vote],
        };
        let (mut runtime, dir) =
            build_test_runtime("sync_gap", chain_id, KeyPair::generate(), Some(model), 1);

        // Stale height <= finalized_height increments stale counter without halting.
        runtime.handle_network_message(
            PeerId("peer_test".into()),
            NetworkMessage::SyncResponse {
                height: 1,
                prev_block_hash: Hash256::ZERO,
                round: 0,
                header_round: 0,
                proposer,
                block_hash: h1_hash,
                commit_qc: h1_qc.clone(),
            },
        );
        assert_eq!(runtime.rejected_stale_messages, 1);
        assert!(runtime.halted_reason.is_none());

        // Non-contiguous height gap increments invalid counter without halting.
        runtime.handle_network_message(
            PeerId("peer_test".into()),
            NetworkMessage::SyncResponse {
                height: 5,
                prev_block_hash: Hash256::ZERO,
                round: 0,
                header_round: 0,
                proposer,
                block_hash: h1_hash,
                commit_qc: h1_qc,
            },
        );
        assert_eq!(runtime.rejected_invalid_messages, 1);
        assert!(runtime.halted_reason.is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cross_round_lock_finalizes_syncs_and_reloads_with_origin_header() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let keys: Vec<KeyPair> = (0..4)
            .map(|i| KeyPair::from_seed_bytes([i as u8; 32]))
            .collect();
        let model = QuorumModel::new(
            keys.iter()
                .map(|kp| ValidatorInfo {
                    address: kp.public_key().derive_address(),
                    voting_power: 100,
                    active: true,
                })
                .collect(),
        )
        .unwrap();
        let p0 = model.select_proposer_round_robin(1, 0).unwrap();
        let block_hash = derive_candidate_block_hash(&chain_id, 1, 0, p0, Hash256::ZERO);
        let commit_votes: Vec<SignedConsensusVote> = keys[..3]
            .iter()
            .map(|kp| {
                SignedConsensusVote::sign_with(
                    ConsensusVote {
                        chain_id: chain_id.clone(),
                        height: 1,
                        round: 1,
                        phase: VotePhase::Commit,
                        block_hash,
                        voter: kp.public_key().derive_address(),
                    },
                    kp,
                )
                .unwrap()
            })
            .collect();
        let commit_qc_r1 = QuorumCertificate {
            chain_id: chain_id.clone(),
            height: 1,
            round: 1,
            phase: VotePhase::Commit,
            block_hash,
            votes: commit_votes,
        };

        // Block originated in round 0, finalized in round 1: commit_finalized_block succeeds
        // and persists header_round = 0, round = 1, proposer = p0.
        let (mut runtime, dir) = build_test_runtime(
            "cross_round",
            chain_id.clone(),
            KeyPair::generate(),
            Some(model.clone()),
            0,
        );
        runtime.commit_finalized_block(
            1,
            Hash256::ZERO,
            0,
            p0,
            block_hash,
            commit_qc_r1.clone(),
            false,
            true,
        );
        assert!(runtime.halted_reason.is_none());
        assert_eq!(runtime.finalized_height, 1);
        let rec = runtime.finalized_blocks.get(&1).unwrap();
        assert_eq!(rec.header_round, 0);
        assert_eq!(rec.round, 1);
        assert_eq!(rec.proposer, p0);

        // Reloading from disk validates the cross-round finalized record cleanly.
        let loaded = load_finalized_blocks(&runtime.store, 1, &chain_id, Some(&model)).unwrap();
        assert_eq!(loaded.get(&1).unwrap().block_hash, block_hash);

        // A lagging node accepts the cross-round SyncResponse without halting.
        let (mut lagging, lag_dir) = build_test_runtime(
            "cross_round_sync",
            chain_id,
            KeyPair::generate(),
            Some(model),
            0,
        );
        lagging.handle_network_message(
            PeerId("peer_leader".into()),
            NetworkMessage::SyncResponse {
                height: 1,
                prev_block_hash: Hash256::ZERO,
                round: 1,
                header_round: 0,
                proposer: p0,
                block_hash,
                commit_qc: commit_qc_r1,
            },
        );
        assert!(lagging.halted_reason.is_none());
        assert_eq!(lagging.finalized_height, 1);

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&lag_dir);
    }

    #[test]
    fn unverifiable_block_proposal_is_rejected_before_voting() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let keys: Vec<KeyPair> = (0..4).map(|_| KeyPair::generate()).collect();
        let model = QuorumModel::new(
            keys.iter()
                .map(|kp| ValidatorInfo {
                    address: kp.public_key().derive_address(),
                    voting_power: 100,
                    active: true,
                })
                .collect(),
        )
        .unwrap();
        let p0 = model.select_proposer_round_robin(1, 0).unwrap();
        let p0_key = keys
            .iter()
            .find(|k| k.public_key().derive_address() == p0)
            .unwrap();
        let p1 = model.select_proposer_round_robin(1, 1).unwrap();
        let p1_key = keys
            .iter()
            .find(|k| k.public_key().derive_address() == p1)
            .unwrap();
        let (mut runtime, dir) = build_test_runtime(
            "unverified_prop",
            chain_id.clone(),
            KeyPair::from_seed_bytes([0x55; 32]),
            Some(model.clone()),
            0,
        );
        runtime.hstate = HeightConsensusState::new(chain_id.clone(), 1);
        let fake_hash = Hash256::from_bytes([0x99; 32]);
        let fake_prop = SignedProposal::sign_with(
            kyrax_consensus::BlockProposal {
                chain_id: chain_id.clone(),
                height: 1,
                round: 0,
                block_hash: fake_hash,
                proposer: p0,
                justification_qc: None,
            },
            p0_key,
        )
        .unwrap();

        // 1. Forged block_hash not matching canonical header -> rejected, no vote signed
        runtime.handle_network_message(
            PeerId("peer_bad".into()),
            NetworkMessage::BlockProposal {
                proposal: fake_prop,
                prev_block_hash: Hash256::ZERO,
                header_round: 0,
                header_proposer: p0,
            },
        );
        assert_eq!(runtime.rejected_invalid_messages, 1);
        assert!(runtime.latest_own_signed_vote.is_none());

        // 2. Cross-round claim (header_round=0 < round=1) without justification_qc -> rejected
        let valid_r0_hash = derive_candidate_block_hash(&chain_id, 1, 0, p0, Hash256::ZERO);
        let missing_qc_prop = SignedProposal::sign_with(
            kyrax_consensus::BlockProposal {
                chain_id,
                height: 1,
                round: 1,
                block_hash: valid_r0_hash,
                proposer: p1,
                justification_qc: None,
            },
            p1_key,
        )
        .unwrap();
        runtime.hstate.current_round = 1;
        runtime.hstate.round_state.round = 1;
        runtime.handle_network_message(
            PeerId("peer_bad".into()),
            NetworkMessage::BlockProposal {
                proposal: missing_qc_prop,
                prev_block_hash: Hash256::ZERO,
                header_round: 0,
                header_proposer: p0,
            },
        );
        assert_eq!(runtime.rejected_invalid_messages, 2);
        assert!(runtime.latest_own_signed_vote.is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_finalized_blocks_validates_multi_block_chain_and_rejects_tampering() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let keys: Vec<KeyPair> = (0..4).map(|_| KeyPair::generate()).collect();
        let model = QuorumModel::new(
            keys.iter()
                .map(|kp| ValidatorInfo {
                    address: kp.public_key().derive_address(),
                    voting_power: 100,
                    active: true,
                })
                .collect(),
        )
        .unwrap();
        let mut store = InMemoryStorage::default();
        let mut prev = Hash256::ZERO;
        let mut records = Vec::new();
        for h in 1..=3u64 {
            let header_round = if h == 2 { 0 } else { 1 };
            let commit_round = 1;
            let proposer = model.select_proposer_round_robin(h, header_round).unwrap();
            let block_hash =
                derive_candidate_block_hash(&chain_id, h, header_round, proposer, prev);
            let votes = keys[..3]
                .iter()
                .map(|kp| {
                    SignedConsensusVote::sign_with(
                        ConsensusVote {
                            chain_id: chain_id.clone(),
                            height: h,
                            round: commit_round,
                            phase: VotePhase::Commit,
                            block_hash,
                            voter: kp.public_key().derive_address(),
                        },
                        kp,
                    )
                    .unwrap()
                })
                .collect();
            let rec = FinalizedBlockRecord {
                height: h,
                prev_block_hash: prev,
                round: commit_round,
                header_round,
                proposer,
                block_hash,
                commit_qc: QuorumCertificate {
                    chain_id: chain_id.clone(),
                    height: h,
                    round: commit_round,
                    phase: VotePhase::Commit,
                    block_hash,
                    votes,
                },
            };
            let next = HeightConsensusState::new(chain_id.clone(), h + 1);
            save_finalized_block_with_watermark(&mut store, &rec, &next, None).unwrap();
            prev = block_hash;
            records.push(rec);
        }

        // Valid 3-block chain (including cross-round h=2) loads cleanly
        assert_eq!(
            load_finalized_blocks(&store, 3, &chain_id, Some(&model))
                .unwrap()
                .len(),
            3
        );

        // Wrong chain_id rejected
        let other_chain = ChainId::new("kyrax-wrong-chain").unwrap();
        assert!(load_finalized_blocks(&store, 3, &other_chain, Some(&model)).is_err());

        // Missing record at height 1 rejected
        let mut missing_store = InMemoryStorage::default();
        let next = HeightConsensusState::new(chain_id.clone(), 3);
        save_finalized_block_with_watermark(&mut missing_store, &records[1], &next, None).unwrap();
        assert!(matches!(
            load_finalized_blocks(&missing_store, 2, &chain_id, Some(&model)),
            Err(NodeError::StorageError(msg)) if msg.contains("missing finalized block record")
        ));

        // Tampered header_round > round rejected
        let mut bad_rec = records[0].clone();
        bad_rec.header_round = bad_rec.round + 1;
        let mut bad_store = InMemoryStorage::default();
        save_finalized_block_with_watermark(&mut bad_store, &bad_rec, &next, None).unwrap();
        assert!(load_finalized_blocks(&bad_store, 1, &chain_id, Some(&model)).is_err());
    }

    #[test]
    fn load_verified_headers_and_halted_runtime_fail_closed() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let keys: Vec<KeyPair> = (0..4).map(|_| KeyPair::generate()).collect();
        let model = QuorumModel::new(
            keys.iter()
                .map(|kp| ValidatorInfo {
                    address: kp.public_key().derive_address(),
                    voting_power: 100,
                    active: true,
                })
                .collect(),
        )
        .unwrap();
        let p0 = model.select_proposer_round_robin(1, 0).unwrap();
        let valid_hash = derive_candidate_block_hash(&chain_id, 1, 0, p0, Hash256::ZERO);

        // Missing header metadata when locked_hash is present must fail closed
        let empty_store = InMemoryStorage::default();
        assert!(load_verified_headers(
            &empty_store,
            1,
            Hash256::ZERO,
            0,
            Some(valid_hash),
            &chain_id,
            Some(&model),
        )
        .is_err());

        // Tampered prev_block_hash in persisted metadata must fail closed
        let mut tampered_store = InMemoryStorage::default();
        let mut bad_headers = BTreeMap::new();
        bad_headers.insert(
            (1, valid_hash),
            VerifiedBlockHeader {
                height: 1,
                prev_block_hash: Hash256::from_bytes([0xee; 32]),
                header_round: 0,
                header_proposer: p0,
                block_hash: valid_hash,
            },
        );
        let raw_bad = serialize_verified_headers(1, &bad_headers).unwrap();
        tampered_store
            .apply_batch(vec![BatchOp::Put {
                namespace: StorageNamespace::ValidatorState,
                key: CONSENSUS_HEADER_META_KEY.to_vec(),
                value: raw_bad,
            }])
            .unwrap();
        assert!(load_verified_headers(
            &tampered_store,
            1,
            Hash256::ZERO,
            0,
            Some(valid_hash),
            &chain_id,
            Some(&model),
        )
        .is_err());

        // Halted runtime ignores consensus messages and round progression, but answers Ping
        let (mut runtime, dir) = build_test_runtime(
            "halted_guard",
            chain_id.clone(),
            KeyPair::from_seed_bytes([0x66; 32]),
            Some(model.clone()),
            0,
        );
        let (tx, mut rx) = mpsc::channel(4);
        let peer_id = PeerId("peer_liveness".into());
        runtime
            .peers
            .insert(peer_id.clone(), PeerHandle { conn_id: 1, tx });
        runtime.halt_consensus("injected persistence error".into());
        let before_state = runtime.hstate.to_bytes().unwrap();

        runtime.progress_consensus();
        runtime.try_emit_new_view(1, 1, &model);
        assert!(runtime.latest_own_signed_vote.is_none());
        assert!(runtime.active_new_views.is_empty());

        let vote = SignedConsensusVote::sign_with(
            ConsensusVote {
                chain_id,
                height: 1,
                round: 0,
                phase: VotePhase::Prepare,
                block_hash: valid_hash,
                voter: keys[1].public_key().derive_address(),
            },
            &keys[1],
        )
        .unwrap();
        runtime.handle_network_message(peer_id.clone(), NetworkMessage::ConsensusVote(vote));
        assert_eq!(runtime.hstate.to_bytes().unwrap(), before_state);
        assert_eq!(
            runtime
                .hstate
                .round_state
                .vote_power_for(&model, VotePhase::Prepare, valid_hash)
                .unwrap(),
            0
        );
        assert_eq!(runtime.rejected_invalid_messages, 0);

        runtime.handle_network_message(peer_id, NetworkMessage::Ping(777));
        assert!(matches!(rx.try_recv(), Ok(NetworkMessage::Pong(777))));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn locked_node_recovers_missing_header_from_stale_round_proposal_without_voting_stale() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let keys: Vec<KeyPair> = (0..4).map(|_| KeyPair::generate()).collect();
        let model = QuorumModel::new(
            keys.iter()
                .map(|kp| ValidatorInfo {
                    address: kp.public_key().derive_address(),
                    voting_power: 100,
                    active: true,
                })
                .collect(),
        )
        .unwrap();
        let p0 = model.select_proposer_round_robin(1, 0).unwrap();
        let p0_key = keys
            .iter()
            .find(|k| k.public_key().derive_address() == p0)
            .unwrap();
        let locked_hash = derive_candidate_block_hash(&chain_id, 1, 0, p0, Hash256::ZERO);
        let prepare_qc = QuorumCertificate {
            chain_id: chain_id.clone(),
            height: 1,
            round: 0,
            phase: VotePhase::Prepare,
            block_hash: locked_hash,
            votes: keys[..3]
                .iter()
                .map(|kp| {
                    SignedConsensusVote::sign_with(
                        ConsensusVote {
                            chain_id: chain_id.clone(),
                            height: 1,
                            round: 0,
                            phase: VotePhase::Prepare,
                            block_hash: locked_hash,
                            voter: kp.public_key().derive_address(),
                        },
                        kp,
                    )
                    .unwrap()
                })
                .collect(),
        };

        let (mut runtime, dir) = build_test_runtime(
            "recover_locked_hdr",
            chain_id.clone(),
            KeyPair::from_seed_bytes([3u8; 32]),
            Some(model.clone()),
            0,
        );
        runtime
            .hstate
            .advance_round(1, Some(prepare_qc), &model)
            .unwrap();
        assert_eq!(runtime.hstate.current_round, 1);
        assert_eq!(runtime.hstate.locked_hash, Some(locked_hash));
        assert!(runtime.verified_headers.is_empty());

        // Late canonical round-0 BlockProposal recovers verified_headers for the locked block
        // WITHOUT voting again for stale round 0.
        let r0_prop = SignedProposal::sign_with(
            kyrax_consensus::BlockProposal {
                chain_id: chain_id.clone(),
                height: 1,
                round: 0,
                block_hash: locked_hash,
                proposer: p0,
                justification_qc: None,
            },
            p0_key,
        )
        .unwrap();
        runtime.handle_network_message(
            PeerId("peer_p0".into()),
            NetworkMessage::BlockProposal {
                proposal: r0_prop,
                prev_block_hash: Hash256::ZERO,
                header_round: 0,
                header_proposer: p0,
            },
        );
        assert!(runtime.verified_headers.contains_key(&(1, locked_hash)));
        assert!(runtime.latest_own_signed_vote.is_none());
        assert_eq!(runtime.rejected_stale_messages, 0);

        let reloaded = load_verified_headers(
            &runtime.store,
            1,
            Hash256::ZERO,
            1,
            Some(locked_hash),
            &chain_id,
            Some(&model),
        )
        .unwrap();
        assert!(reloaded.contains_key(&(1, locked_hash)));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn peer_discovery_rejects_unspecified_and_caps_known_addrs() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let (mut runtime, dir) =
            build_test_runtime("peer_addr_guard", chain_id, KeyPair::generate(), None, 0);
        runtime.config.p2p_advertise_addr = Some("kyrax-node-1:26656".to_string());

        runtime.handle_network_message(
            PeerId("peer_wildcard".into()),
            NetworkMessage::PeerAnnounce {
                listen_addr: "0.0.0.0:26656".to_string(),
                peer_id: PeerId("peer_wildcard".into()),
            },
        );
        assert_eq!(runtime.rejected_invalid_messages, 1);
        assert!(runtime.known_addrs.is_empty());

        runtime.handle_network_message(
            PeerId("peer_self_adv".into()),
            NetworkMessage::PeerAnnounce {
                listen_addr: "kyrax-node-1:26656".to_string(),
                peer_id: PeerId("peer_self_adv".into()),
            },
        );
        assert!(runtime.known_addrs.is_empty());

        let flood: Vec<String> = (1..=400)
            .map(|i| format!("10.0.{}.{}:26656", i / 250, (i % 250) + 1))
            .chain(["[::]:26656".to_string(), "bad/path:26656".to_string()])
            .collect();
        runtime
            .handle_network_message(PeerId("peer_flood".into()), NetworkMessage::PeerList(flood));
        assert_eq!(runtime.known_addrs.len(), MAX_KNOWN_PEER_ADDRS);
        assert!(!runtime.known_addrs.contains("[::]:26656"));
        assert!(!runtime.known_addrs.contains("bad/path:26656"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_round_state_clears_stale_view_change_slots_for_round_65_plus() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let (mut runtime, dir) =
            build_test_runtime("prune_vc_slots", chain_id, KeyPair::generate(), None, 0);

        let limit = MAX_VIEW_CHANGE_SLOTS as Round;
        for r in 1..=limit {
            runtime.view_change_pool.insert((1, r), BTreeMap::new());
            runtime.sent_view_changes.insert((1, r));
            runtime.sent_new_views.insert((1, r));
        }
        assert_eq!(runtime.view_change_pool.len(), MAX_VIEW_CHANGE_SLOTS);

        runtime.prune_round_state_at_height(1, limit);
        assert!(runtime.view_change_pool.is_empty());
        assert_eq!(runtime.sent_view_changes.len(), 1);
        assert!(runtime.sent_view_changes.contains(&(1, limit)));
        assert_eq!(runtime.sent_new_views.len(), 1);
        assert!(runtime.sent_new_views.contains(&(1, limit)));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn p2p_key_atomic_write_leaves_no_temp_and_rejects_symlink() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("kyrax_p2p_sec_{nanos}"));
        let _ = fs::remove_dir_all(&dir);
        let key_path = dir.join(DEFAULT_P2P_KEY_FILE);

        let identity = load_or_create_p2p_identity(&key_path).unwrap();
        assert!(!identity.peer_id.0.is_empty());

        for entry in fs::read_dir(&dir).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            assert!(!name.contains(".tmp"), "unexpected temp file left: {name}");
        }

        #[cfg(unix)]
        {
            let link_path = dir.join("p2p_link.key");
            std::os::unix::fs::symlink(&key_path, &link_path).unwrap();
            assert!(verify_p2p_key_permissions(&link_path).is_err());
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_rate_limiter_windows_evicts_stale_transient_peers() {
        let policy = RateLimitPolicy::default();
        let max_peers = policy.max_inbound_peers;
        let limiter = StdMutex::new(PeerRateLimiter::new(policy));
        let t0 = 1_000_000u64;
        for i in 0..max_peers {
            let pid = PeerId(format!("transient-{i}"));
            limiter.lock().unwrap().check_message(&pid, t0).unwrap();
        }
        let newcomer = PeerId("honest-newcomer".into());
        assert_eq!(
            limiter.lock().unwrap().check_message(&newcomer, t0 + 1),
            Err(NetworkError::MaxPeersExceeded)
        );

        let before_ttl = t0 + RATE_LIMIT_WINDOW_TTL_SEC;
        prune_rate_limiter_windows(&limiter, before_ttl);
        assert_eq!(limiter.lock().unwrap().tracked_peer_count(), max_peers);

        let after_ttl = t0 + RATE_LIMIT_WINDOW_TTL_SEC + 1;
        prune_rate_limiter_windows(&limiter, after_ttl);
        assert_eq!(limiter.lock().unwrap().tracked_peer_count(), 0);
        limiter
            .lock()
            .unwrap()
            .check_message(&newcomer, after_ttl)
            .unwrap();
    }

    #[test]
    fn commit_quorum_never_persists_finalized_height_state_snapshot() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let keys: Vec<KeyPair> = (0..4)
            .map(|i| KeyPair::from_seed_bytes([i as u8; 32]))
            .collect();
        let validators: Vec<ValidatorInfo> = keys
            .iter()
            .map(|kp| ValidatorInfo {
                address: kp.public_key().derive_address(),
                voting_power: 100,
                active: true,
            })
            .collect();
        let model = QuorumModel::new(validators).unwrap();
        let proposer = model.select_proposer_round_robin(1, 0).unwrap();
        let block_hash = derive_candidate_block_hash(&chain_id, 1, 0, proposer, Hash256::ZERO);
        let (mut runtime, dir) = build_test_runtime(
            "atomic_commit_snapshot",
            chain_id.clone(),
            KeyPair::from_seed_bytes([0; 32]),
            Some(model.clone()),
            0,
        );
        let header = VerifiedBlockHeader {
            height: 1,
            prev_block_hash: Hash256::ZERO,
            header_round: 0,
            header_proposer: proposer,
            block_hash,
        };
        runtime.verified_headers.insert((1, block_hash), header);

        for phase in [VotePhase::Prepare, VotePhase::PreCommit] {
            for kp in &keys[0..3] {
                let vote = SignedConsensusVote::sign_with(
                    ConsensusVote {
                        chain_id: chain_id.clone(),
                        height: 1,
                        round: 0,
                        phase,
                        block_hash,
                        voter: kp.public_key().derive_address(),
                    },
                    kp,
                )
                .unwrap();
                runtime.handle_network_message(
                    PeerId("peer-test".into()),
                    NetworkMessage::ConsensusVote(vote),
                );
            }
        }
        // First two Commit votes keep height 1 active without finalizing.
        for kp in &keys[0..2] {
            let vote = SignedConsensusVote::sign_with(
                ConsensusVote {
                    chain_id: chain_id.clone(),
                    height: 1,
                    round: 0,
                    phase: VotePhase::Commit,
                    block_hash,
                    voter: kp.public_key().derive_address(),
                },
                kp,
            )
            .unwrap();
            runtime.handle_network_message(
                PeerId("peer-test".into()),
                NetworkMessage::ConsensusVote(vote),
            );
        }
        assert_eq!(runtime.finalized_height, 0);

        // 3rd Commit vote reaches quorum and MUST atomically persist block 1 + height 2 snapshot.
        let third = SignedConsensusVote::sign_with(
            ConsensusVote {
                chain_id: chain_id.clone(),
                height: 1,
                round: 0,
                phase: VotePhase::Commit,
                block_hash,
                voter: keys[2].public_key().derive_address(),
            },
            &keys[2],
        )
        .unwrap();
        runtime.handle_network_message(
            PeerId("peer-test".into()),
            NetworkMessage::ConsensusVote(third),
        );

        assert_eq!(runtime.finalized_height, 1);
        assert_eq!(runtime.hstate.height, 2);
        assert!(runtime.hstate.finalized_hash.is_none());
        let stored_height = runtime.store.get_latest_height().unwrap();
        assert_eq!(stored_height, Some(1));
        let persisted = ValidatorNode::load_height_state(&runtime.store)
            .unwrap()
            .expect("next height snapshot persisted");
        assert_eq!(persisted.height, 2);
        assert!(persisted.finalized_hash.is_none());
        assert!(persisted.validate_persisted(&model).is_ok());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn p2p_static_identity_debug_redacts_private() {
        let id = P2pStaticIdentity {
            private: vec![0x42; 32],
            public: vec![0x99; 32],
            peer_id: PeerId("peer_test".into()),
        };
        let formatted = format!("{id:?}");
        assert!(formatted.contains("REDACTED"));
        assert!(!formatted.contains("66, 66"));
    }

    #[test]
    fn commit_without_header_skips_signing_and_preserves_watermark() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let keys: Vec<KeyPair> = (0..4)
            .map(|i| KeyPair::from_seed_bytes([i as u8; 32]))
            .collect();
        let validators: Vec<ValidatorInfo> = keys
            .iter()
            .map(|kp| ValidatorInfo {
                address: kp.public_key().derive_address(),
                voting_power: 100,
                active: true,
            })
            .collect();
        let model = QuorumModel::new(validators).unwrap();
        let proposer = model.select_proposer_round_robin(1, 0).unwrap();
        let block_hash = derive_candidate_block_hash(&chain_id, 1, 0, proposer, Hash256::ZERO);
        let (mut runtime, dir) = build_test_runtime(
            "commit_header_guard",
            chain_id.clone(),
            KeyPair::from_seed_bytes([0; 32]),
            Some(model.clone()),
            0,
        );
        runtime.proposed_rounds.insert((1, 0));

        for phase in [VotePhase::Prepare, VotePhase::PreCommit] {
            for kp in &keys[0..3] {
                let vote = SignedConsensusVote::sign_with(
                    ConsensusVote {
                        chain_id: chain_id.clone(),
                        height: 1,
                        round: 0,
                        phase,
                        block_hash,
                        voter: kp.public_key().derive_address(),
                    },
                    kp,
                )
                .unwrap();
                runtime.hstate.record_vote(&model, vote).unwrap();
            }
        }
        assert_eq!(
            runtime.hstate.round_state.precommitted_hash,
            Some(block_hash)
        );
        assert!(!runtime.verified_headers.contains_key(&(1, block_hash)));

        runtime.progress_consensus();
        assert_ne!(
            runtime.validator.watermark().last_phase,
            Some(VotePhase::Commit)
        );
        assert_eq!(
            runtime
                .hstate
                .round_state
                .vote_power_for(&model, VotePhase::Commit, block_hash)
                .unwrap(),
            0
        );
        assert!(runtime.halted_reason.is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_snapshot_caps_finalized_blocks() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let (mut runtime, dir) = build_test_runtime(
            "status_block_cap",
            chain_id.clone(),
            KeyPair::from_seed_bytes([0; 32]),
            None,
            0,
        );
        let total = (MAX_RPC_BLOCKS_RETURNED + 20) as BlockHeight;
        for h in 1..=total {
            let hash = Hash256::from_bytes([h as u8; 32]);
            let record = FinalizedBlockRecord {
                height: h,
                prev_block_hash: Hash256::ZERO,
                round: 0,
                header_round: 0,
                proposer: Address::default(),
                block_hash: hash,
                commit_qc: QuorumCertificate {
                    chain_id: chain_id.clone(),
                    height: h,
                    round: 0,
                    phase: VotePhase::Commit,
                    block_hash: hash,
                    votes: Vec::new(),
                },
            };
            runtime.finalized_blocks.insert(h, record);
        }
        runtime.finalized_height = total;

        let status = runtime.status_snapshot();
        assert_eq!(status.finalized_blocks.len(), MAX_RPC_BLOCKS_RETURNED);
        assert_eq!(
            status.finalized_blocks.first().map(|b| b.height),
            Some(total - MAX_RPC_BLOCKS_RETURNED as BlockHeight + 1)
        );
        assert_eq!(
            status.finalized_blocks.last().map(|b| b.height),
            Some(total)
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_rate_limiter_enforces_quota_and_prunes_stale_ips() {
        let mut limiter = HttpRateLimiter::new();
        let ip: IpAddr = "127.0.0.1".parse().unwrap();
        for _ in 0..MAX_HTTP_REQUESTS_PER_SEC {
            assert!(limiter.allow(ip, 1_000));
        }
        assert!(!limiter.allow(ip, 1_000));
        assert!(limiter.allow(ip, 1_001));
    }

    #[test]
    fn parse_blocks_pagination_clamps_bounds() {
        assert_eq!(parse_blocks_pagination(None), (MAX_RPC_BLOCKS_RETURNED, 0));
        assert_eq!(parse_blocks_pagination(Some("limit=10&offset=5")), (10, 5));
        assert_eq!(parse_blocks_pagination(Some("limit=0")), (1, 0));
        assert_eq!(
            parse_blocks_pagination(Some("limit=99999&offset=3")),
            (MAX_RPC_BLOCKS_RETURNED, 3)
        );
    }
}
