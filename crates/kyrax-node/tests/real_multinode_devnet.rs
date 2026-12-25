use kyrax_consensus::{ConsensusVote, QuorumCertificate, SignedConsensusVote, VotePhase};
use kyrax_cryptography::KeyPair;
use kyrax_network::{
    dial_noise_tcp, generate_noise_static_keypair, NetworkMessage, TransportConfig,
};
use kyrax_node::daemon::{
    NodeIdentitySummary, NodeRpcStatus, RpcBlockSummary, RpcHealthResponse, RpcPeersResponse,
    RpcValidatorEntry,
};
use kyrax_node::{GenesisConfig, GenesisValidator};
use kyrax_types::{ChainId, Hash256};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct DevnetGuard {
    root_dir: PathBuf,
    children: Vec<Option<Child>>,
}

impl DevnetGuard {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root_dir = std::env::temp_dir().join(format!("{name}_{}_{nanos}", std::process::id()));
        fs::create_dir_all(&root_dir).expect("create devnet root");
        Self {
            root_dir,
            children: Vec::new(),
        }
    }

    fn kill_slot(&mut self, idx: usize) {
        if let Some(mut c) = self.children[idx].take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    fn kill_all(&mut self) {
        for idx in 0..self.children.len() {
            self.kill_slot(idx);
        }
    }
}

impl Drop for DevnetGuard {
    fn drop(&mut self) {
        self.kill_all();
        let _ = fs::remove_dir_all(&self.root_dir);
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .expect("bind ephemeral port")
        .local_addr()
        .expect("local_addr")
        .port()
}

fn http_get_raw(addr: &str, path: &str) -> Result<String, String> {
    let sock: SocketAddr = addr.parse().map_err(|e| format!("bad addr: {e}"))?;
    let mut stream = TcpStream::connect_timeout(&sock, Duration::from_secs(1))
        .map_err(|e| format!("connect {addr}: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|e| format!("{e}"))?;
    let req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("{e}"))?;
    let mut raw = String::new();
    stream
        .read_to_string(&mut raw)
        .map_err(|e| format!("{e}"))?;
    let (headers, body) = raw
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("malformed HTTP: {raw}"))?;
    let status = headers.lines().next().unwrap_or("");
    if !status.contains("200 OK") {
        return Err(format!("non-200 status '{status}': {body}"));
    }
    Ok(body.to_string())
}

fn http_get_json<T: serde::de::DeserializeOwned>(addr: &str, path: &str) -> Result<T, String> {
    let body = http_get_raw(addr, path)?;
    serde_json::from_str(&body).map_err(|e| format!("JSON parse {path}: {e}; body={body}"))
}

fn dump_diagnostics(root_dir: &Path, specs: &[NodeSpec]) {
    for s in specs {
        let status = http_get_json::<NodeRpcStatus>(&s.rpc_bind, "/status")
            .map(|st| {
                format!(
                    "peers={} height={} round={} finalized={} halted={:?} reason={:?}",
                    st.connected_peers,
                    st.current_height,
                    st.current_round,
                    st.finalized_height,
                    st.halted,
                    st.halted_reason
                )
            })
            .unwrap_or_else(|e| format!("rpc_err={e}"));
        let log_path = root_dir.join(format!("{}.stderr.log", s.node_id));
        let stderr_tail = fs::read_to_string(&log_path)
            .map(|raw| {
                let lines: Vec<&str> = raw.lines().collect();
                let start = lines.len().saturating_sub(15);
                lines[start..].join(" | ")
            })
            .unwrap_or_default();
        eprintln!("[DIAG {}] {status}; stderr={stderr_tail}", s.node_id);
    }
}

fn wait_until<F, D>(timeout: Duration, desc: &str, mut cond: F, on_timeout: D)
where
    F: FnMut() -> bool,
    D: FnOnce(),
{
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return;
        }
        std::thread::sleep(Duration::from_millis(75));
    }
    on_timeout();
    panic!("Timed out after {timeout:?} waiting for: {desc}");
}

#[derive(Clone)]
struct NodeSpec {
    node_id: String,
    data_dir: PathBuf,
    key_file: PathBuf,
    p2p_bind: String,
    rpc_bind: String,
    metrics_bind: String,
    identity: NodeIdentitySummary,
}

fn spawn_node(
    bin: &str,
    spec: &NodeSpec,
    genesis_path: &Path,
    bootstrap: &str,
    log_dir: &Path,
) -> Child {
    let stderr_path = log_dir.join(format!("{}.stderr.log", spec.node_id));
    let stderr_file = File::create(&stderr_path).expect("create node stderr log");
    Command::new(bin)
        .env("KYRAX_NODE_ID", &spec.node_id)
        .env("KYRAX_NETWORK", "local-devnet")
        .env("KYRAX_CHAIN_ID", "kyrax-local-devnet-0")
        .env("KYRAX_VALIDATOR_MODE", "persistent-devnet")
        .env("KYRAX_DATA_DIR", &spec.data_dir)
        .env("KYRAX_KEY_FILE", &spec.key_file)
        .env("KYRAX_P2P_BIND", &spec.p2p_bind)
        .env("KYRAX_RPC_BIND", &spec.rpc_bind)
        .env("KYRAX_METRICS_BIND", &spec.metrics_bind)
        .env("KYRAX_SERVE_METRICS", "1")
        .env("KYRAX_BOOTSTRAP_PEERS", bootstrap)
        .env("KYRAX_GENESIS_FILE", genesis_path)
        .env("KYRAX_BLOCK_INTERVAL_MS", "150")
        .env("KYRAX_ROUND_TIMEOUT_MS", "800")
        .env("KYRAX_MAX_HEIGHT", "30")
        .env("KYRAX_LOG_LEVEL", "warn")
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_file))
        .spawn()
        .unwrap_or_else(|e| panic!("failed spawning {}: {e}", spec.node_id))
}

/// Verifies all 12 multi-process requirements across 4 real OS processes (kyrax-node-1..4):
/// 1) 4-node startup, 2) P2P discovery, 3) first block finality, 4) identical block hashes,
/// 5) 1-node shutdown, 6) 3-node quorum finality, 7) node restart & sync,
/// 8) discovery-isolated 2v2 topology & heal (not a network-layer partition), 9) forged vote rejection,
/// 10) stale/replay rejection, 11) double-finalization rejection, 12) restart state persistence,
///
/// Plus all 6 RPC endpoints (/health, /status, /api/v1/blocks, /api/v1/validators, /api/v1/peers, /metrics).
#[test]
fn real_multinode_devnet_all_twelve_scenarios_and_rpc_endpoints() {
    let bin = env!("CARGO_BIN_EXE_kyrax-node");
    let mut guard = DevnetGuard::new("kyrax_real_12");

    let mut used = BTreeSet::new();
    let mut p2p = Vec::new();
    let mut rpc = Vec::new();
    let mut metrics = Vec::new();
    for _ in 0..12 {
        let mut p = free_port();
        while !used.insert(p) {
            p = free_port();
        }
        if p2p.len() < 4 {
            p2p.push(format!("127.0.0.1:{p}"));
        } else if rpc.len() < 4 {
            rpc.push(format!("127.0.0.1:{p}"));
        } else {
            metrics.push(format!("127.0.0.1:{p}"));
        }
    }

    let mut specs = Vec::new();
    for i in 0..4 {
        let node_id = format!("kyrax-node-{}", i + 1);
        let data_dir = guard.root_dir.join(format!("node-{}", i + 1));
        fs::create_dir_all(&data_dir).unwrap();
        let key_file = data_dir.join("validator.key");
        let out = Command::new(bin)
            .arg("--init-keys-only")
            .env("KYRAX_NODE_ID", &node_id)
            .env("KYRAX_NETWORK", "local-devnet")
            .env("KYRAX_CHAIN_ID", "kyrax-local-devnet-0")
            .env("KYRAX_VALIDATOR_MODE", "persistent-devnet")
            .env("KYRAX_DATA_DIR", &data_dir)
            .env("KYRAX_KEY_FILE", &key_file)
            .env("KYRAX_P2P_BIND", &p2p[i])
            .env("KYRAX_RPC_BIND", &rpc[i])
            .output()
            .unwrap();
        assert!(out.status.success());
        let identity: NodeIdentitySummary = serde_json::from_slice(&out.stdout).unwrap();
        specs.push(NodeSpec {
            node_id,
            data_dir,
            key_file,
            p2p_bind: p2p[i].clone(),
            rpc_bind: rpc[i].clone(),
            metrics_bind: metrics[i].clone(),
            identity,
        });
    }

    let genesis = GenesisConfig {
        chain_id: "kyrax-local-devnet-0".to_string(),
        target_block_time_ms: 250,
        validators: specs
            .iter()
            .map(|s| GenesisValidator {
                id: s.node_id.clone(),
                address: s.identity.validator_address.clone(),
                voting_power: 100,
            })
            .collect(),
    };
    let genesis_path = guard.root_dir.join("genesis.json");
    fs::write(
        &genesis_path,
        serde_json::to_string_pretty(&genesis).unwrap(),
    )
    .unwrap();
    let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
    let quorum_model = genesis.to_quorum_model().unwrap();

    // Scenarios 1, 2, 3, 4: Spawn kyrax-node-1..4, auto-discover 3 peers, finalize identical heights 1 & 2
    for (i, spec) in specs.iter().enumerate() {
        let boot = if i == 0 { "" } else { p2p[i - 1].as_str() };
        guard.children.push(Some(spawn_node(
            bin,
            spec,
            &genesis_path,
            boot,
            &guard.root_dir,
        )));
    }

    wait_until(
        Duration::from_secs(20),
        "4 real nodes discover peers=3 and finalize >= height 2",
        || {
            specs.iter().all(|s| {
                http_get_json::<NodeRpcStatus>(&s.rpc_bind, "/status")
                    .map(|st| st.connected_peers == 3 && st.finalized_height >= 2)
                    .unwrap_or(false)
            })
        },
        || dump_diagnostics(&guard.root_dir, &specs),
    );

    // Verify all 6 required RPC endpoints (/health, /status, /api/v1/blocks, /api/v1/validators, /api/v1/peers, /metrics)
    let mut h2_hashes = BTreeSet::new();
    let mut stale_vote_h1 = None;
    for s in &specs {
        let health: RpcHealthResponse = http_get_json(&s.rpc_bind, "/health").unwrap();
        assert_eq!(health.status, "ok");
        assert_eq!(
            health.consensus_status,
            "RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE"
        );
        assert!(!health.is_live_network);
        assert_eq!(health.connected_peers, 3);

        let blocks: Vec<RpcBlockSummary> = http_get_json(&s.rpc_bind, "/api/v1/blocks").unwrap();
        assert!(blocks.len() >= 2);
        let h2_blk = blocks
            .iter()
            .find(|b| b.height == 2)
            .expect("height 2 in /api/v1/blocks");
        h2_blk.commit_qc.verify(&chain_id, &quorum_model).unwrap();
        h2_hashes.insert(h2_blk.block_hash.clone());
        if stale_vote_h1.is_none() {
            stale_vote_h1 = blocks
                .iter()
                .find(|b| b.height == 1)
                .and_then(|b| b.commit_qc.votes.first().cloned());
        }

        let vals: Vec<RpcValidatorEntry> =
            http_get_json(&s.rpc_bind, "/api/v1/validators").unwrap();
        assert_eq!(vals.len(), 4);
        assert_eq!(vals.iter().filter(|v| v.is_self).count(), 1);

        let peers: RpcPeersResponse = http_get_json(&s.rpc_bind, "/api/v1/peers").unwrap();
        assert_eq!(peers.connected_peers, 3);
        assert_eq!(peers.peers.len(), 3);

        let metrics_txt = http_get_raw(&s.metrics_bind, "/metrics").unwrap();
        assert!(metrics_txt.contains("kyrax_connected_peers 3"));
        assert!(metrics_txt.contains("RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE"));
    }
    assert_eq!(
        h2_hashes.len(),
        1,
        "all 4 nodes must agree on height 2 hash"
    );
    let stale_vote_h1 = stale_vote_h1.expect("height 1 vote");

    // Scenarios 5, 6, 7, 12: Kill kyrax-node-4 -> remaining 3 finalize height 3 -> restart node-4 -> sync & persist
    guard.kill_slot(3);
    wait_until(
        Duration::from_secs(20),
        "remaining 3 nodes finalize height >= 3 after node-4 shutdown",
        || {
            specs[..3].iter().all(|s| {
                http_get_json::<NodeRpcStatus>(&s.rpc_bind, "/status")
                    .map(|st| st.connected_peers == 2 && st.finalized_height >= 3)
                    .unwrap_or(false)
            })
        },
        || dump_diagnostics(&guard.root_dir, &specs[..3]),
    );
    let h3_hash = http_get_json::<RpcBlockSummary>(&specs[0].rpc_bind, "/api/v1/blocks/3")
        .unwrap()
        .block_hash;

    guard.children[3] = Some(spawn_node(
        bin,
        &specs[3],
        &genesis_path,
        &p2p[0],
        &guard.root_dir,
    ));
    wait_until(
        Duration::from_secs(20),
        "restarted node-4 reconnects, preserves watermark, and syncs height 3",
        || {
            http_get_json::<NodeRpcStatus>(&specs[3].rpc_bind, "/status")
                .map(|st| {
                    st.connected_peers == 3
                        && st.finalized_height >= 3
                        && st.watermark.last_height >= 2
                })
                .unwrap_or(false)
        },
        || dump_diagnostics(&guard.root_dir, &specs),
    );
    let h3_node4 = http_get_json::<RpcBlockSummary>(&specs[3].rpc_bind, "/api/v1/blocks/3")
        .unwrap()
        .block_hash;
    assert_eq!(
        h3_node4, h3_hash,
        "restarted node-4 synced identical height 3 hash"
    );

    // Scenarios 9, 10, 11 (Attacks over live Noise XX TCP against kyrax-node-1):
    // Forged signature vote + insufficient/conflicting Commit QC (double-finalization attempt) + stale vote + Ping replay
    let val1_p2p: SocketAddr = specs[0].p2p_bind.parse().unwrap();
    let baseline = http_get_json::<NodeRpcStatus>(&specs[0].rpc_bind, "/status").unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let atk_kp = generate_noise_static_keypair().unwrap();
        let mut conn = dial_noise_tcp(
            val1_p2p,
            &atk_kp.private,
            TransportConfig::devnet_default(chain_id.clone()),
        )
        .await
        .unwrap();

        // 9. Forged Ed25519 signature vote
        let fake_kp = KeyPair::generate();
        let mut forged = SignedConsensusVote::sign_with(
            ConsensusVote {
                chain_id: chain_id.clone(),
                height: 99,
                round: 0,
                phase: VotePhase::Prepare,
                block_hash: Hash256::from_bytes([0xde; 32]),
                voter: fake_kp.public_key().derive_address(),
            },
            &fake_kp,
        )
        .unwrap();
        forged.vote.voter = kyrax_types::Address::from_bytes(
            *Hash256::from_hex(
                specs[0]
                    .identity
                    .validator_address
                    .strip_prefix("kyx1_")
                    .unwrap(),
            )
            .unwrap()
            .as_bytes(),
        );
        conn.send_message(&NetworkMessage::ConsensusVote(forged))
            .await
            .unwrap();

        // 11. Insufficient / conflicting Commit QC double-finalization injection
        let bogus_qc = QuorumCertificate {
            chain_id: chain_id.clone(),
            height: baseline.finalized_height,
            round: 0,
            phase: VotePhase::Commit,
            block_hash: Hash256::from_bytes([0xba; 32]),
            votes: vec![stale_vote_h1.clone()],
        };
        conn.send_message(&NetworkMessage::QuorumCertificate(bogus_qc))
            .await
            .unwrap();

        // 10. Stale height-1 vote + duplicate Ping(9999) replay
        conn.send_message(&NetworkMessage::ConsensusVote(stale_vote_h1))
            .await
            .unwrap();
        conn.send_message(&NetworkMessage::Ping(9999))
            .await
            .unwrap();
        for _ in 0..20 {
            if matches!(
                conn.recv_message(None).await,
                Ok(NetworkMessage::Pong(9999))
            ) {
                break;
            }
        }
        conn.send_message(&NetworkMessage::Ping(9999))
            .await
            .unwrap();
        conn.send_message(&NetworkMessage::Ping(10000))
            .await
            .unwrap();
        for _ in 0..20 {
            if matches!(
                conn.recv_message(None).await,
                Ok(NetworkMessage::Pong(10000))
            ) {
                break;
            }
        }
    });
    let post_atk = http_get_json::<NodeRpcStatus>(&specs[0].rpc_bind, "/status").unwrap();
    assert!(
        post_atk.rejected_invalid_messages >= baseline.rejected_invalid_messages + 2,
        "forged vote & invalid Commit QC must be rejected"
    );
    assert!(
        post_atk.rejected_stale_messages >= baseline.rejected_stale_messages + 2,
        "stale vote & replayed frame must be rejected"
    );

    // Scenario 8 & 11: Discovery-isolated 2v2 topology & heal + No Double Finalization.
    // This is NOT a network-layer partition: node-3/node-4 are restarted on new P2P ports
    // with only side-B bootstrap discovery. It tests topology isolation and late-QC handling,
    // but does not prove resistance to a firewall-enforced or packet-level network split.
    // Neither 2-node cluster has >= 267 voting power.
    guard.kill_slot(2);
    guard.kill_slot(3);
    wait_until(
        Duration::from_secs(10),
        "discovery-isolated side A settles to peers=1",
        || {
            specs[..2].iter().all(|s| {
                http_get_json::<NodeRpcStatus>(&s.rpc_bind, "/status")
                    .map(|st| st.connected_peers == 1)
                    .unwrap_or(false)
            })
        },
        || dump_diagnostics(&guard.root_dir, &specs[..2]),
    );

    let mut part_spec3 = specs[2].clone();
    let mut part_spec4 = specs[3].clone();
    part_spec3.p2p_bind = format!("127.0.0.1:{}", free_port());
    part_spec4.p2p_bind = format!("127.0.0.1:{}", free_port());
    guard.children[2] = Some(spawn_node(
        bin,
        &part_spec3,
        &genesis_path,
        &part_spec4.p2p_bind,
        &guard.root_dir,
    ));
    guard.children[3] = Some(spawn_node(
        bin,
        &part_spec4,
        &genesis_path,
        &part_spec3.p2p_bind,
        &guard.root_dir,
    ));
    wait_until(
        Duration::from_secs(30),
        "discovery-isolated side B forms peers=1 link",
        || {
            specs[2..].iter().all(|s| {
                http_get_json::<NodeRpcStatus>(&s.rpc_bind, "/status")
                    .map(|st| st.connected_peers == 1)
                    .unwrap_or(false)
            })
        },
        || dump_diagnostics(&guard.root_dir, &specs[2..]),
    );

    // Snapshot every certificate already known anywhere in the four-node network
    // before evaluating the partition. A valid QC assembled before isolation may be
    // delivered late and finalized after isolation; that is not a safety violation.
    // What must never happen is creation/acceptance of a previously unseen QC by
    // either two-validator partition (two of four validators are below the 2/3 quorum).
    let mut pre_partition_certificates = BTreeSet::new();
    let mut part_h_a = Vec::new();
    let mut part_h_b = Vec::new();
    for s in &specs {
        let status: NodeRpcStatus = http_get_json(&s.rpc_bind, "/status").unwrap();
        let blocks: Vec<RpcBlockSummary> = http_get_json(&s.rpc_bind, "/api/v1/blocks").unwrap();
        for block in blocks {
            pre_partition_certificates.insert((block.height, block.block_hash));
        }
        if s.node_id == specs[0].node_id || s.node_id == specs[1].node_id {
            part_h_a.push(status.finalized_height);
        } else {
            part_h_b.push(status.finalized_height);
        }
    }

    std::thread::sleep(Duration::from_millis(1600));

    for (side, side_specs, baseline_heights) in
        [("A", &specs[..2], &part_h_a), ("B", &specs[2..], &part_h_b)]
    {
        for (i, s) in side_specs.iter().enumerate() {
            let status: NodeRpcStatus = http_get_json(&s.rpc_bind, "/status").unwrap();
            let blocks: Vec<RpcBlockSummary> =
                http_get_json(&s.rpc_bind, "/api/v1/blocks").unwrap();

            assert!(
                status.finalized_height >= baseline_heights[i],
                "Side {side} finalized height must never move backwards"
            );

            for block in blocks.iter().filter(|b| b.height > baseline_heights[i]) {
                assert!(
                    pre_partition_certificates.contains(&(block.height, block.block_hash.clone())),
                    "Side {side} finalized a block with a QC not observed before partition: height={}, hash={}",
                    block.height,
                    block.block_hash
                );
                block.commit_qc.verify(&chain_id, &quorum_model).unwrap();
            }
        }
    }

    // Heal discovery isolation: reconnect node-3 & node-4 to full cluster -> all 4 converge on identical next height
    let target_heal_h = part_h_a.into_iter().chain(part_h_b).max().unwrap() + 1;
    guard.kill_slot(2);
    guard.kill_slot(3);
    guard.children[2] = Some(spawn_node(
        bin,
        &specs[2],
        &genesis_path,
        &p2p[0],
        &guard.root_dir,
    ));
    guard.children[3] = Some(spawn_node(
        bin,
        &specs[3],
        &genesis_path,
        &p2p[1],
        &guard.root_dir,
    ));

    wait_until(
        Duration::from_secs(25),
        "healed 4-node network reconnects peers=3 and finalizes target_heal_h",
        || {
            specs.iter().all(|s| {
                http_get_json::<NodeRpcStatus>(&s.rpc_bind, "/status")
                    .map(|st| st.connected_peers == 3 && st.finalized_height >= target_heal_h)
                    .unwrap_or(false)
            })
        },
        || dump_diagnostics(&guard.root_dir, &specs),
    );

    let mut heal_hashes = BTreeSet::new();
    for s in &specs {
        let blk = http_get_json::<RpcBlockSummary>(
            &s.rpc_bind,
            &format!("/api/v1/blocks/{target_heal_h}"),
        )
        .unwrap();
        blk.commit_qc.verify(&chain_id, &quorum_model).unwrap();
        heal_hashes.insert(blk.block_hash);
    }
    assert_eq!(
        heal_hashes.len(),
        1,
        "after partition heal, all 4 nodes must converge on one single block hash at height {target_heal_h}"
    );
    println!(
        "All 12 real OS-process devnet scenarios passed; healed height={} hash={}",
        target_heal_h,
        heal_hashes.iter().next().unwrap()
    );
}
