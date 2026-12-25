use kyrax_consensus::{
    BlockProposal, ConsensusVote, SignedConsensusVote, SignedProposal, VotePhase,
};
use kyrax_core::{SignedTransaction, TransactionPayload};
use kyrax_cryptography::KeyPair;
use kyrax_network::{
    dial_noise_tcp, generate_noise_static_keypair, NetworkMessage, TransportConfig,
};
use kyrax_node::daemon::{NodeIdentitySummary, NodeRpcStatus};
use kyrax_node::{GenesisConfig, GenesisValidator};
use kyrax_types::{ChainId, Hash256};
use kyrax_validator::{FileKeyManager, KeyManager};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct ScenarioClusterGuard {
    root_dir: PathBuf,
    children: Vec<Option<Child>>,
}

impl ScenarioClusterGuard {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root_dir = std::env::temp_dir().join(format!("{name}_{}_{nanos}", std::process::id()));
        fs::create_dir_all(&root_dir).expect("create scenario temp dir");
        Self {
            root_dir,
            children: Vec::new(),
        }
    }

    fn kill_all(&mut self) {
        for slot in &mut self.children {
            if let Some(mut child) = slot.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

impl Drop for ScenarioClusterGuard {
    fn drop(&mut self) {
        self.kill_all();
        let _ = fs::remove_dir_all(&self.root_dir);
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .expect("bind port")
        .local_addr()
        .unwrap()
        .port()
}

fn http_status(addr: &str) -> Result<NodeRpcStatus, String> {
    let sock: SocketAddr = addr.parse().map_err(|e| format!("{e}"))?;
    let mut s = TcpStream::connect_timeout(&sock, Duration::from_secs(1))
        .map_err(|e| format!("connect {addr}: {e}"))?;
    s.set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|e| format!("{e}"))?;
    s.write_all(
        format!("GET /status HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n").as_bytes(),
    )
    .map_err(|e| format!("{e}"))?;
    let mut raw = String::new();
    s.read_to_string(&mut raw).map_err(|e| format!("{e}"))?;
    let (_, body) = raw
        .split_once("\r\n\r\n")
        .ok_or_else(|| "bad HTTP".to_string())?;
    serde_json::from_str(body).map_err(|e| format!("{e}"))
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
    panic!("Timed out waiting for: {desc}");
}

#[derive(Clone)]
struct NodeSpec {
    node_id: String,
    data_dir: PathBuf,
    key_file: PathBuf,
    p2p_bind: String,
    rpc_bind: String,
    metrics_bind: String,
    bootstrap_peers: String,
    identity: NodeIdentitySummary,
}

fn dump_diagnostics(root_dir: &Path, specs: &[NodeSpec]) {
    for s in specs {
        let status = http_status(&s.rpc_bind)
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

fn spawn_node(bin: &str, spec: &NodeSpec, genesis_path: &Path, log_dir: &Path) -> Child {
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
        .env("KYRAX_BOOTSTRAP_PEERS", &spec.bootstrap_peers)
        .env("KYRAX_GENESIS_FILE", genesis_path)
        .env("KYRAX_BLOCK_INTERVAL_MS", "150")
        .env("KYRAX_ROUND_TIMEOUT_MS", "800")
        .env("KYRAX_MAX_HEIGHT", "20")
        .env("KYRAX_LOG_LEVEL", "warn")
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_file))
        .spawn()
        .expect("spawn node")
}

/// Scenario 4 (Two validators disconnected -> safe quorum halt -> 3rd returns -> finality resumes)
/// AND Scenario 5 & 7 (Live P2P Byzantine equivocation & stale BlockProposal rejection).
#[test]
fn two_validator_disconnect_halts_safely_and_byzantine_equivocation_rejected_over_p2p() {
    let bin = env!("CARGO_BIN_EXE_kyrax-node");
    let mut guard = ScenarioClusterGuard::new("kyrax_scenarios");

    let mut ports = BTreeSet::new();
    let mut p2p = Vec::new();
    let mut rpc = Vec::new();
    let mut metrics = Vec::new();
    for _ in 0..12 {
        let mut p = free_port();
        while !ports.insert(p) {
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
        let node_id = format!("scen-node-{}", i + 1);
        let data_dir = guard.root_dir.join(format!("n{}", i + 1));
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
        let identity: NodeIdentitySummary =
            serde_json::from_slice(&out.stdout).expect("parse summary");
        let bootstrap_peers = if i == 0 {
            String::new()
        } else {
            p2p[i - 1].clone()
        };
        specs.push(NodeSpec {
            node_id,
            data_dir,
            key_file,
            p2p_bind: p2p[i].clone(),
            rpc_bind: rpc[i].clone(),
            metrics_bind: metrics[i].clone(),
            bootstrap_peers,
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

    for spec in &specs {
        guard
            .children
            .push(Some(spawn_node(bin, spec, &genesis_path, &guard.root_dir)));
    }

    wait_until(
        Duration::from_secs(20),
        "all 4 nodes connect and finalize height >= 1",
        || {
            specs.iter().all(|s| {
                http_status(&s.rpc_bind)
                    .map(|st| st.connected_peers == 3 && st.finalized_height >= 1)
                    .unwrap_or(false)
            })
        },
        || dump_diagnostics(&guard.root_dir, &specs),
    );

    // Test Scenario 5 & 7 over live Noise XX TCP against node-1:
    // Load node-4's key from disk purely inside this local test to simulate a Byzantine node-4
    // sending conflicting Prepare votes (equivocation) + a stale height-0 BlockProposal.
    let node4_km = FileKeyManager::load_or_create(&specs[3].key_file).unwrap();
    let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
    let model = genesis.to_quorum_model().unwrap();
    let val1_p2p: SocketAddr = specs[0].p2p_bind.parse().unwrap();
    let before = http_status(&specs[0].rpc_bind).unwrap();
    let cur_h = before.current_height.max(2);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let noise_kp = generate_noise_static_keypair().unwrap();
        let mut conn = dial_noise_tcp(
            val1_p2p,
            &noise_kp.private,
            TransportConfig::devnet_default(chain_id.clone()),
        )
        .await
        .unwrap();

        // Stale height-0 BlockProposal -> must be rejected as stale
        let p0_addr = model.select_proposer_round_robin(0, 0).unwrap();
        let prop0_owner = specs
            .iter()
            .position(|s| s.identity.validator_address == p0_addr.to_string())
            .unwrap();
        let owner_km = FileKeyManager::load_or_create(&specs[prop0_owner].key_file).unwrap();
        let prop_payload = BlockProposal {
            chain_id: chain_id.clone(),
            height: 0,
            round: 0,
            block_hash: Hash256::from_bytes([0x12; 32]),
            proposer: owner_km.address(),
            justification_qc: None,
        };
        let prop_sig = owner_km
            .sign_digest(prop_payload.signing_digest().unwrap().as_bytes())
            .unwrap();
        let stale_prop = SignedProposal {
            proposal: prop_payload,
            proposer_public_key: owner_km.public_key(),
            signature: prop_sig,
        };
        conn.send_message(&NetworkMessage::BlockProposal {
            proposal: stale_prop,
            prev_block_hash: Hash256::ZERO,
            header_round: 0,
            header_proposer: owner_km.address(),
        })
        .await
        .unwrap();

        // Equivocation: two conflicting Prepare votes for future slot `(cur_h + 2, round = 2)` on node-4's key
        let hash_a = Hash256::from_bytes([0xa1; 32]);
        let hash_b = Hash256::from_bytes([0xb2; 32]);
        let vote_a_payload = ConsensusVote {
            chain_id: chain_id.clone(),
            height: cur_h + 2,
            round: 2,
            phase: VotePhase::Prepare,
            block_hash: hash_a,
            voter: node4_km.address(),
        };
        let sig_a = node4_km
            .sign_digest(vote_a_payload.signing_digest().unwrap().as_bytes())
            .unwrap();
        let v_a = SignedConsensusVote {
            vote: vote_a_payload,
            voter_public_key: node4_km.public_key(),
            signature: sig_a,
        };
        let vote_b_payload = ConsensusVote {
            chain_id: chain_id.clone(),
            height: cur_h + 2,
            round: 2,
            phase: VotePhase::Prepare,
            block_hash: hash_b,
            voter: node4_km.address(),
        };
        let sig_b = node4_km
            .sign_digest(vote_b_payload.signing_digest().unwrap().as_bytes())
            .unwrap();
        let v_b = SignedConsensusVote {
            vote: vote_b_payload,
            voter_public_key: node4_km.public_key(),
            signature: sig_b,
        };
        conn.send_message(&NetworkMessage::ConsensusVote(v_a))
            .await
            .unwrap();
        conn.send_message(&NetworkMessage::ConsensusVote(v_b))
            .await
            .unwrap();
        // Ping/Pong barrier guarantees node-1's runtime loop has processed all 3 preceding messages in FIFO order
        conn.send_message(&NetworkMessage::Ping(8888))
            .await
            .unwrap();
        let mut got_pong = false;
        for _ in 0..24 {
            if let Ok(msg) = conn.recv_message(None).await {
                if matches!(msg, NetworkMessage::Pong(8888)) {
                    got_pong = true;
                    break;
                }
            } else {
                break;
            }
        }
        assert!(
            got_pong,
            "node-1 must reply Pong(8888) after processing attack messages"
        );
    });

    let after = http_status(&specs[0].rpc_bind).unwrap();
    println!(
        "Scenario 5 & 7 rejection on node-1: invalid {} -> {}, stale {} -> {}",
        before.rejected_invalid_messages,
        after.rejected_invalid_messages,
        before.rejected_stale_messages,
        after.rejected_stale_messages
    );
    assert!(
        after.rejected_stale_messages > before.rejected_stale_messages,
        "stale height-0 BlockProposal must increment rejected_stale_messages"
    );
    assert!(
        after.rejected_invalid_messages > before.rejected_invalid_messages,
        "Byzantine equivocation (two conflicting Prepare votes from node-4) must increment rejected_invalid_messages"
    );

    // Scenario 4: Kill BOTH node-3 and node-4 (only 2/4 = 200 power < 267 threshold online)
    for idx in [2usize, 3usize] {
        if let Some(mut c) = guard.children[idx].take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    wait_until(
        Duration::from_secs(10),
        "remaining 2 nodes detect peers=1 (2 validators offline)",
        || {
            specs[..2].iter().all(|s| {
                http_status(&s.rpc_bind)
                    .map(|st| st.connected_peers == 1)
                    .unwrap_or(false)
            })
        },
        || dump_diagnostics(&guard.root_dir, &specs[..2]),
    );

    let halted_h1 = http_status(&specs[0].rpc_bind).unwrap().finalized_height;
    let halted_h2 = http_status(&specs[1].rpc_bind).unwrap().finalized_height;
    std::thread::sleep(Duration::from_millis(1800));
    let post_wait_h1 = http_status(&specs[0].rpc_bind).unwrap().finalized_height;
    let post_wait_h2 = http_status(&specs[1].rpc_bind).unwrap().finalized_height;
    assert_eq!(
        post_wait_h1, halted_h1,
        "with 2 validators offline (<2/3 quorum), node-1 MUST halt finality safely"
    );
    assert_eq!(
        post_wait_h2, halted_h2,
        "with 2 validators offline (<2/3 quorum), node-2 MUST halt finality safely"
    );

    // Bring node-3 back online -> 3/4 (300 >= 267) quorum restored -> consensus MUST resume
    guard.children[2] = Some(spawn_node(bin, &specs[2], &genesis_path, &guard.root_dir));
    wait_until(
        Duration::from_secs(30),
        "liveness resumes once 3rd validator reconnects",
        || {
            specs[..3].iter().all(|s| {
                http_status(&s.rpc_bind)
                    .map(|st| st.finalized_height > halted_h1)
                    .unwrap_or(false)
            })
        },
        || dump_diagnostics(&guard.root_dir, &specs[..3]),
    );
    println!(
        "Scenario 4 verified: halted safely at height={} with 2/4 online, resumed to height={} when 3rd joined",
        halted_h1,
        http_status(&specs[0].rpc_bind).unwrap().finalized_height
    );
}

#[test]
fn measure_ed25519_transaction_and_vote_verification_latency() {
    let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
    let mut txs = Vec::with_capacity(500);
    let mut votes = Vec::with_capacity(500);
    for i in 0..500u64 {
        let kp = KeyPair::generate();
        let recipient = KeyPair::generate().public_key().derive_address();
        let payload = TransactionPayload {
            chain_id: chain_id.clone(),
            sender: kp.public_key().derive_address(),
            recipient,
            amount: 10,
            fee_unit: 1,
            nonce: i,
            memo: Vec::new(),
        };
        let digest = payload.signing_digest().unwrap();
        txs.push(SignedTransaction {
            payload,
            sender_public_key: kp.public_key(),
            signature: kp.sign(digest.as_bytes()),
        });

        let v = kyrax_consensus::ConsensusVote {
            chain_id: chain_id.clone(),
            height: i + 1,
            round: 0,
            phase: VotePhase::Prepare,
            block_hash: Hash256::from_bytes([0xab; 32]),
            voter: kp.public_key().derive_address(),
        };
        votes.push(SignedConsensusVote::sign_with(v, &kp).unwrap());
    }

    let tx_start = Instant::now();
    for tx in &txs {
        tx.verify_signature_and_sender().unwrap();
    }
    let tx_total_us = tx_start.elapsed().as_micros();

    let vote_start = Instant::now();
    for v in &votes {
        v.verify(&chain_id).unwrap();
    }
    let vote_total_us = vote_start.elapsed().as_micros();

    println!(
        "Perf(Ed25519 verify x500): tx_total={}us ({:.2}us/tx), vote_total={}us ({:.2}us/vote)",
        tx_total_us,
        tx_total_us as f64 / 500.0,
        vote_total_us,
        vote_total_us as f64 / 500.0
    );
}
