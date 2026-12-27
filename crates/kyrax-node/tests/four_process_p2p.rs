use kyrax_consensus::{ConsensusVote, SignedConsensusVote, VotePhase};
use kyrax_cryptography::KeyPair;
use kyrax_network::{
    dial_noise_tcp, generate_noise_static_keypair, NetworkMessage, TransportConfig,
};
use kyrax_node::daemon::{NodeIdentitySummary, NodeRpcStatus, RpcBlockSummary};
use kyrax_node::{GenesisConfig, GenesisValidator};
use kyrax_types::{ChainId, Hash256};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

struct TestClusterGuard {
    root_dir: PathBuf,
    children: Vec<Option<Child>>,
}

impl TestClusterGuard {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos();
        let root_dir = std::env::temp_dir().join(format!("{name}_{}_{nanos}", std::process::id()));
        fs::create_dir_all(&root_dir).expect("create temp cluster root");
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

impl Drop for TestClusterGuard {
    fn drop(&mut self) {
        self.kill_all();
        let _ = fs::remove_dir_all(&self.root_dir);
    }
}

fn allocate_free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().expect("local_addr").port()
}

fn http_get_json<T: serde::de::DeserializeOwned>(addr: &str, path: &str) -> Result<T, String> {
    let sock: SocketAddr = addr.parse().map_err(|e| format!("bad addr: {e}"))?;
    let mut stream = TcpStream::connect_timeout(&sock, Duration::from_secs(1))
        .map_err(|e| format!("connect {addr}: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|e| format!("set_read_timeout: {e}"))?;
    let req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("write req: {e}"))?;

    let mut raw = String::new();
    stream
        .read_to_string(&mut raw)
        .map_err(|e| format!("read resp: {e}"))?;

    let (headers, body) = raw
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("malformed HTTP response: {raw}"))?;
    let status_line = headers.lines().next().unwrap_or("");
    if !status_line.contains("200 OK") {
        return Err(format!("non-200 status '{status_line}': {body}"));
    }
    serde_json::from_str(body).map_err(|e| format!("JSON parse error for {path}: {e}; body={body}"))
}

fn http_get_text(addr: &str, path: &str) -> Result<String, String> {
    let sock: SocketAddr = addr.parse().map_err(|e| format!("bad addr: {e}"))?;
    let mut stream = TcpStream::connect_timeout(&sock, Duration::from_secs(1))
        .map_err(|e| format!("connect {addr}: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|e| format!("set_read_timeout: {e}"))?;
    let req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("write req: {e}"))?;

    let mut raw = String::new();
    stream
        .read_to_string(&mut raw)
        .map_err(|e| format!("read resp: {e}"))?;

    let (headers, body) = raw
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("malformed HTTP response: {raw}"))?;
    let status_line = headers.lines().next().unwrap_or("");
    if !status_line.contains("200 OK") {
        return Err(format!("non-200 status '{status_line}': {body}"));
    }
    Ok(body.to_string())
}

fn read_proc_rss_kib(pid: u32) -> Option<u64> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let num = rest.split_whitespace().next()?.parse::<u64>().ok()?;
            return Some(num);
        }
    }
    None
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

fn run_init_keys(
    bin: &str,
    node_id: &str,
    data_dir: &Path,
    key_file: &Path,
    p2p_bind: &str,
    rpc_bind: &str,
) -> NodeIdentitySummary {
    let out = Command::new(bin)
        .arg("--init-keys-only")
        .env("KYRAX_NODE_ID", node_id)
        .env("KYRAX_NETWORK", "local-devnet")
        .env("KYRAX_CHAIN_ID", "kyrax-local-devnet-0")
        .env("KYRAX_VALIDATOR_MODE", "persistent-devnet")
        .env("KYRAX_DATA_DIR", data_dir)
        .env("KYRAX_KEY_FILE", key_file)
        .env("KYRAX_P2P_BIND", p2p_bind)
        .env("KYRAX_RPC_BIND", rpc_bind)
        .output()
        .expect("run kyrax-node --init-keys-only");
    assert!(
        out.status.success(),
        "--init-keys-only failed for {node_id}: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).expect("utf8 stdout");
    serde_json::from_str::<NodeIdentitySummary>(stdout.trim())
        .expect("parse NodeIdentitySummary JSON")
}

fn spawn_node_process(bin: &str, spec: &NodeSpec, genesis_path: &Path, log_dir: &Path) -> Child {
    let stderr_path = log_dir.join(format!("{}.stderr.log", spec.node_id));
    let stderr_file = File::create(&stderr_path).expect("create stderr log file");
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
        .env("KYRAX_ROUND_TIMEOUT_MS", "1000")
        .env("KYRAX_MAX_HEIGHT", "6")
        .env("KYRAX_LOG_LEVEL", "warn")
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_file))
        .spawn()
        .unwrap_or_else(|e| panic!("failed to spawn {}: {e}", spec.node_id))
}

#[test]
fn four_real_node_processes_discover_consensus_reject_attacks_and_recover() {
    let bin = env!("CARGO_BIN_EXE_kyrax-node");
    let mut guard = TestClusterGuard::new("kyrax_4proc_p2p");

    // 1. Allocate 12 distinct localhost TCP ports (4 P2P, 4 RPC, 4 Metrics)
    let mut p2p_addrs = Vec::new();
    let mut rpc_addrs = Vec::new();
    let mut metrics_addrs = Vec::new();
    let mut used_ports = BTreeSet::new();
    for _ in 0..12 {
        let mut p = allocate_free_port();
        while !used_ports.insert(p) {
            p = allocate_free_port();
        }
        if p2p_addrs.len() < 4 {
            p2p_addrs.push(format!("127.0.0.1:{p}"));
        } else if rpc_addrs.len() < 4 {
            rpc_addrs.push(format!("127.0.0.1:{p}"));
        } else {
            metrics_addrs.push(format!("127.0.0.1:{p}"));
        }
    }

    let mut specs = Vec::new();
    for i in 0..4 {
        let node_id = format!("kyrax-dev-node-{}", i + 1);
        let data_dir = guard.root_dir.join(format!("node-{}", i + 1));
        fs::create_dir_all(&data_dir).expect("create node data_dir");
        let key_file = data_dir.join("validator.key");
        let identity = run_init_keys(
            bin,
            &node_id,
            &data_dir,
            &key_file,
            &p2p_addrs[i],
            &rpc_addrs[i],
        );

        // Chain topology (node1 <- node2 <- node3 <- node4) forces real P2P discovery (PeerAnnounce/PeerList)
        let bootstrap_peers = if i == 0 {
            String::new()
        } else {
            p2p_addrs[i - 1].clone()
        };

        // Verify separate key files exist immediately after --init-keys-only
        assert!(key_file.exists(), "validator.key must exist for {node_id}");
        assert!(
            data_dir.join("p2p_static.key").exists(),
            "p2p_static.key must exist for {node_id}"
        );
        #[cfg(unix)]
        {
            let vmode = fs::metadata(&key_file).unwrap().permissions().mode() & 0o777;
            let pmode = fs::metadata(data_dir.join("p2p_static.key"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(vmode, 0o600);
            assert_eq!(pmode, 0o600);
        }

        specs.push(NodeSpec {
            node_id,
            data_dir,
            key_file,
            p2p_bind: p2p_addrs[i].clone(),
            rpc_bind: rpc_addrs[i].clone(),
            metrics_bind: metrics_addrs[i].clone(),
            bootstrap_peers,
            identity,
        });
    }

    // Confirm 4 distinct validator addresses & 4 distinct P2P PeerIds
    let val_addrs: BTreeSet<String> = specs
        .iter()
        .map(|s| s.identity.validator_address.clone())
        .collect();
    let peer_ids: BTreeSet<String> = specs.iter().map(|s| s.identity.peer_id.clone()).collect();
    assert_eq!(val_addrs.len(), 4);
    assert_eq!(peer_ids.len(), 4);

    // 2. Write shared non-secret genesis.json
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
        serde_json::to_string_pretty(&genesis).expect("serialize genesis"),
    )
    .expect("write genesis.json");

    // 3. Spawn 4 real OS processes
    let cluster_start = Instant::now();
    for spec in &specs {
        let child = spawn_node_process(bin, spec, &genesis_path, &guard.root_dir);
        guard.children.push(Some(child));
    }

    // 4. Wait for real P2P discovery (each node connected to all 3 peers) & finality at height >= 2
    wait_until(
        Duration::from_secs(20),
        "all 4 nodes discover all 3 peers and finalize height >= 2",
        || {
            specs.iter().all(|s| {
                http_get_json::<NodeRpcStatus>(&s.rpc_bind, "/status")
                    .map(|st| {
                        assert_eq!(
                            st.consensus_status,
                            "RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE"
                        );
                        assert!(!st.is_live_network);
                        st.connected_peers == 3 && st.finalized_height >= 2
                    })
                    .unwrap_or(false)
            })
        },
        || dump_diagnostics(&guard.root_dir, &specs),
    );
    let boot_to_h2_ms = cluster_start.elapsed().as_millis();

    // Verify dedicated Prometheus /metrics endpoint & real /proc VmRSS memory footprint on all 4 OS processes
    for (idx, s) in specs.iter().enumerate() {
        let metrics_body = http_get_text(&s.metrics_bind, "/metrics")
            .unwrap_or_else(|e| panic!("{} failed /metrics on {}: {e}", s.node_id, s.metrics_bind));
        assert!(metrics_body.contains("kyrax_is_live_network 0"));
        assert!(metrics_body.contains("RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE"));
        assert!(metrics_body.contains("kyrax_connected_peers 3"));
        assert!(metrics_body.contains("kyrax_finalized_height "));
        let rss_kib = guard.children[idx]
            .as_ref()
            .and_then(|c| read_proc_rss_kib(c.id()))
            .unwrap_or(0);
        println!(
            "Perf(Boot & Metrics {}): boot_to_h2={}ms | metrics_bind={} | VmRSS={}KiB",
            s.node_id, boot_to_h2_ms, s.metrics_bind, rss_kib
        );
    }

    // 5. Verify separate persisted storage files, identical block hashes, and cryptographic
    //    Commit QC + per-validator Ed25519 signatures on heights 1 & 2
    let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
    let quorum_model = genesis.to_quorum_model().expect("valid quorum model");
    for s in &specs {
        assert!(
            s.data_dir.join("node_state.stg").exists(),
            "node_state.stg must exist for {} after consensus",
            s.node_id
        );
        let st = http_get_json::<NodeRpcStatus>(&s.rpc_bind, "/status").unwrap();
        let own_vote = st
            .latest_signed_vote
            .unwrap_or_else(|| panic!("{} must have signed at least one vote", s.node_id));
        own_vote.verify(&chain_id).unwrap_or_else(|e| {
            panic!("{} own vote signature verification failed: {e}", s.node_id)
        });
        assert_eq!(
            own_vote.vote.voter.to_string(),
            s.identity.validator_address,
            "own vote voter address must match {} validator address",
            s.node_id
        );
    }

    let mut stale_height1_vote = None;
    for h in [1u64, 2u64] {
        let mut hashes = BTreeSet::new();
        for s in &specs {
            let blk = http_get_json::<RpcBlockSummary>(&s.rpc_bind, &format!("/block/{h}"))
                .unwrap_or_else(|e| panic!("{} failed /block/{h}: {e}", s.node_id));
            blk.commit_qc
                .verify(&chain_id, &quorum_model)
                .unwrap_or_else(|e| {
                    panic!(
                        "{} Commit QC verification failed at height {h}: {e}",
                        s.node_id
                    )
                });
            assert!(
                blk.voter_count >= 3,
                "expected Commit QC quorum (>=3) on {} height {h}, got {}",
                s.node_id,
                blk.voter_count
            );
            for signed_vote in &blk.commit_qc.votes {
                signed_vote.verify(&chain_id).unwrap_or_else(|e| {
                    panic!(
                        "individual vote signature verify failed on {} height {h}: {e}",
                        s.node_id
                    )
                });
            }
            for voter in &blk.voters {
                assert!(
                    val_addrs.contains(voter),
                    "unexpected voter {voter} in Commit QC on height {h}"
                );
            }
            if h == 1 && stale_height1_vote.is_none() {
                stale_height1_vote = blk.commit_qc.votes.first().cloned();
            }
            hashes.insert(blk.block_hash);
        }
        assert_eq!(
            hashes.len(),
            1,
            "all 4 independent nodes must agree on identical block hash at height {h}"
        );
    }
    let stale_height1_vote = stale_height1_vote.expect("height 1 Commit QC must have votes");

    // 6. Real TCP Noise attack tests against live val-1 process
    let val1_p2p: SocketAddr = specs[0].p2p_bind.parse().unwrap();
    let baseline_st = http_get_json::<NodeRpcStatus>(&specs[0].rpc_bind, "/status").unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        let attacker_kp = generate_noise_static_keypair().unwrap();

        // (a) Wrong chain_id must be rejected at Noise XX handshake
        let wrong_cfg =
            TransportConfig::devnet_default(ChainId::new("kyrax-attacker-chain-99").unwrap());
        let wrong_res = dial_noise_tcp(val1_p2p, &attacker_kp.private, wrong_cfg).await;
        assert!(
            wrong_res.is_err(),
            "wrong chain_id peer must be rejected during Noise XX handshake"
        );

        // (b) Valid chain_id connection sending forged vote + stale height-1 consensus vote + replay Ping
        let valid_cfg =
            TransportConfig::devnet_default(ChainId::new("kyrax-local-devnet-0").unwrap());
        let mut conn = dial_noise_tcp(val1_p2p, &attacker_kp.private, valid_cfg)
            .await
            .expect("attacker Noise dial with valid chain_id");

        // Forged consensus vote (random key signature for node-1's address -> invalid signature)
        let fake_kp = KeyPair::generate();
        let node1_addr_hex = specs[0]
            .identity
            .validator_address
            .strip_prefix("kyx1_")
            .unwrap();
        let node1_addr_bytes = Hash256::from_hex(node1_addr_hex).unwrap();
        let forged_vote = ConsensusVote {
            chain_id: ChainId::new("kyrax-local-devnet-0").unwrap(),
            height: 99,
            round: 0,
            phase: VotePhase::Prepare,
            block_hash: Hash256::ZERO,
            voter: fake_kp.public_key().derive_address(),
        };
        let mut signed_forged = SignedConsensusVote::sign_with(forged_vote, &fake_kp).unwrap();
        // Overwrite voter to node-1 so signature definitely mismatches voter address
        signed_forged.vote.voter = kyrax_types::Address::from_bytes(*node1_addr_bytes.as_bytes());
        conn.send_message(&NetworkMessage::ConsensusVote(signed_forged))
            .await
            .unwrap();

        // Stale real height-1 ConsensusVote injected while val-1 is at height >= 2
        conn.send_message(&NetworkMessage::ConsensusVote(stale_height1_vote))
            .await
            .unwrap();

        // Send Ping(7777) and measure real Noise XX TCP Ping -> Pong RTT
        let ping_start = Instant::now();
        conn.send_message(&NetworkMessage::Ping(7777))
            .await
            .unwrap();
        let mut got_pong = false;
        for _ in 0..16 {
            if let Ok(msg) = conn.recv_message(None).await {
                if matches!(msg, NetworkMessage::Pong(7777)) {
                    got_pong = true;
                    break;
                }
            } else {
                break;
            }
        }
        assert!(got_pong, "val-1 must reply Pong(7777) to first Ping(7777)");
        println!(
            "Perf(P2P Noise XX localhost RTT): ping_pong_us={}",
            ping_start.elapsed().as_micros()
        );

        // Replay exact same Ping(7777) frame -> triggers ReplayCache on val-1 (is_stale = true)
        conn.send_message(&NetworkMessage::Ping(7777))
            .await
            .unwrap();
        // A replayed frame is rejected by the transport replay cache. It may close
        // the connection without incrementing the consensus stale-message counter,
        // so verify the transport behavior directly instead of coupling two metrics.
        let mut replay_received_pong = false;
        for _ in 0..16 {
            match tokio::time::timeout(Duration::from_millis(100), conn.recv_message(None)).await {
                Ok(Ok(NetworkMessage::Pong(7777))) => {
                    replay_received_pong = true;
                    break;
                }
                Ok(Ok(_)) => {}
                Ok(Err(_)) | Err(_) => break,
            }
        }
        assert!(
            !replay_received_pong,
            "val-1 must not answer a replayed Ping(7777)"
        );
    });

    // (c) Malformed non-Noise / oversized raw TCP bytes must be rejected by listener without crashing
    {
        let mut raw_stream = TcpStream::connect_timeout(&val1_p2p, Duration::from_secs(1))
            .expect("raw TCP connect to val-1");
        raw_stream
            .write_all(&[0xff, 0xff, 0xff, 0xff, 0xde, 0xad, 0xbe, 0xef])
            .expect("write malformed frame");
        let _ = raw_stream.flush();
        std::thread::sleep(Duration::from_millis(150));
    }

    let after_attack_st = http_get_json::<NodeRpcStatus>(&specs[0].rpc_bind, "/status").unwrap();
    println!(
        "Attack rejection on val-1: invalid {} -> {}, stale {} -> {}",
        baseline_st.rejected_invalid_messages,
        after_attack_st.rejected_invalid_messages,
        baseline_st.rejected_stale_messages,
        after_attack_st.rejected_stale_messages
    );
    assert!(
        after_attack_st.rejected_invalid_messages > baseline_st.rejected_invalid_messages,
        "val-1 must record rejected invalid/forged/malformed messages (before={}, after={})",
        baseline_st.rejected_invalid_messages,
        after_attack_st.rejected_invalid_messages
    );
    assert!(
        after_attack_st.rejected_stale_messages > baseline_st.rejected_stale_messages,
        "val-1 must record the rejected stale height-1 vote (before={}, after={})",
        baseline_st.rejected_stale_messages,
        after_attack_st.rejected_stale_messages
    );

    // 7. Kill val-4 OS process, confirm TCP disconnect observed on val-1..3, and advance consensus to height 3
    if let Some(mut val4_child) = guard.children[3].take() {
        let _ = val4_child.kill();
        let _ = val4_child.wait();
    }

    wait_until(
        Duration::from_secs(20),
        "remaining 3 nodes detect val-4 disconnect (peers=2) and finalize height >= 3",
        || {
            specs[..3].iter().all(|s| {
                http_get_json::<NodeRpcStatus>(&s.rpc_bind, "/status")
                    .map(|st| st.connected_peers == 2 && st.finalized_height >= 3)
                    .unwrap_or(false)
            })
        },
        || dump_diagnostics(&guard.root_dir, &specs[..3]),
    );

    let h3_blk =
        http_get_json::<RpcBlockSummary>(&specs[0].rpc_bind, "/block/3").expect("val-1 /block/3");
    h3_blk
        .commit_qc
        .verify(&chain_id, &quorum_model)
        .expect("height 3 Commit QC must verify");
    let h3_hash = h3_blk.block_hash;

    // 8. Restart val-4 OS process using identical persisted data_dir / key_file / watermark
    let rejoin_start = Instant::now();
    let restarted_val4 = spawn_node_process(bin, &specs[3], &genesis_path, &guard.root_dir);
    guard.children[3] = Some(restarted_val4);

    wait_until(
        Duration::from_secs(25),
        "restarted val-4 reconnects and syncs height 3",
        || {
            http_get_json::<NodeRpcStatus>(&specs[3].rpc_bind, "/status")
                .map(|st| st.connected_peers == 3 && st.finalized_height >= 3)
                .unwrap_or(false)
        },
        || dump_diagnostics(&guard.root_dir, &specs),
    );
    let reconnect_sync_ms = rejoin_start.elapsed().as_millis();
    println!(
        "Perf(val-4 restart reconnect+sync): {}ms",
        reconnect_sync_ms
    );

    wait_until(
        Duration::from_secs(25),
        "all 4 nodes finalize and expose block 4",
        || {
            specs.iter().all(|s| {
                let status_ready = http_get_json::<NodeRpcStatus>(&s.rpc_bind, "/status")
                    .map(|st| st.connected_peers == 3 && st.finalized_height >= 4)
                    .unwrap_or(false);
                status_ready && http_get_json::<RpcBlockSummary>(&s.rpc_bind, "/block/4").is_ok()
            })
        },
        || dump_diagnostics(&guard.root_dir, &specs),
    );

    let val4_st = http_get_json::<NodeRpcStatus>(&specs[3].rpc_bind, "/status").unwrap();
    assert_eq!(
        val4_st.validator_address,
        specs[3].identity.validator_address
    );
    assert_eq!(val4_st.peer_id, specs[3].identity.peer_id);
    assert!(
        val4_st.watermark.last_height >= 2,
        "val-4 persisted SigningWatermark must be preserved across process restart (got {})",
        val4_st.watermark.last_height
    );

    // Verify val-4 synced the exact same block hash on height 3 and all 4 agreed on height 4
    let val4_h3 = http_get_json::<RpcBlockSummary>(&specs[3].rpc_bind, "/block/3")
        .expect("val-4 /block/3")
        .block_hash;
    assert_eq!(
        val4_h3, h3_hash,
        "restarted val-4 must sync identical height 3 hash"
    );

    let mut h4_hashes = BTreeSet::new();
    for s in &specs {
        let st = http_get_json::<NodeRpcStatus>(&s.rpc_bind, "/status").unwrap();
        let blk4 = http_get_json::<RpcBlockSummary>(&s.rpc_bind, "/block/4")
            .unwrap_or_else(|e| panic!("{} failed /block/4: {e}", s.node_id));
        blk4.commit_qc
            .verify(&chain_id, &quorum_model)
            .unwrap_or_else(|e| panic!("{} height 4 Commit QC verify failed: {e}", s.node_id));
        assert!(blk4.voter_count >= 3);
        for voter in &blk4.voters {
            assert!(val_addrs.contains(voter));
        }
        if let Some(own_vote) = st.latest_signed_vote.as_ref() {
            own_vote
                .verify(&chain_id)
                .expect("own vote Ed25519 sig valid");
            println!(
                "Node {} | peer_id={} | peers={} | finalized_h={} | h4_hash={} | qc_voters={} | wm_h={} | vote_sig_ok=true",
                st.node_id,
                st.peer_id,
                st.connected_peers,
                st.finalized_height,
                blk4.block_hash,
                blk4.voter_count,
                st.watermark.last_height
            );
        } else {
            // A restarted validator may catch up from a verified Commit QC without
            // signing a new vote. Its persisted watermark is checked above; the
            // finalized block's QC is independently verified for every node here.
            assert_eq!(
                st.node_id, specs[3].node_id,
                "only restarted val-4 may lack an in-memory latest signed vote"
            );
            assert!(
                st.watermark.last_height >= 2,
                "restarted val-4 must retain its signing watermark"
            );
            println!(
                "Node {} | peer_id={} | peers={} | finalized_h={} | h4_hash={} | qc_voters={} | wm_h={} | vote_sig_ok=not-emitted-after-restart",
                st.node_id,
                st.peer_id,
                st.connected_peers,
                st.finalized_height,
                blk4.block_hash,
                blk4.voter_count,
                st.watermark.last_height
            );
        }
        h4_hashes.insert(blk4.block_hash);
    }
    assert_eq!(
        h4_hashes.len(),
        1,
        "all 4 nodes must agree on identical block hash at height 4 after val-4 rejoin"
    );
}
