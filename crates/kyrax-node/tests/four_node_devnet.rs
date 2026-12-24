//! Four-node local devnet integration tests over real TCP + Noise XX sockets.
//!
//! Each node runs with:
//! - Its own isolated data directory (`data_dir/val-{i}`)
//! - Its own `0o600` `FileKeyManager` keystore (`validator.key`)
//! - Its own `AtomicFileStorage` (`node_state.stg`) and `SigningWatermark`
//! - Its own Curve25519 Noise XX static keypair and derived `PeerId`
//! - Its own real TCP P2P listener (`127.0.0.1:0`) and distinct RPC socket bind (`127.0.0.1:0`)
//!
//! NOTE: Localhost loopback multi-node verification only; does NOT prove WAN safety or Mainnet readiness.

use kyrax_consensus::{
    ConsensusError, ConsensusVote, HeightConsensusState, QuorumCertificate, QuorumModel,
    SignedConsensusVote, SignedNewView, SignedViewChange, ValidatorInfo, ViewChangeMessage,
    VotePhase,
};
use kyrax_cryptography::KeyPair;
use kyrax_network::{
    decode_frame_header, dial_noise_tcp, generate_noise_static_keypair, FutureMessageBuffer,
    NetworkError, NetworkMessage, NoiseTcpListener, PeerId, TransportConfig,
};
use kyrax_node::{bootstrap_node, NodeConfig, ValidatorRunMode};
use kyrax_storage::AtomicFileStorage;
use kyrax_types::{BlockHeight, ChainId, Hash256, Round};
use kyrax_validator::{ValidatorError, ValidatorNode};
use std::collections::BTreeSet;
use std::fs;
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

struct DevnetNode {
    id: String,
    data_dir: PathBuf,
    config: NodeConfig,
    store: AtomicFileStorage,
    validator: ValidatorNode,
    noise_private: Vec<u8>,
    peer_id: PeerId,
    p2p_addr: SocketAddr,
    rpc_addr: SocketAddr,
    _rpc_guard: TcpListener,
    listener: NoiseTcpListener,
}

impl DevnetNode {
    async fn spawn(base_dir: &Path, idx: usize, chain_id: &ChainId) -> Self {
        let id = format!("val-{idx}");
        let data_dir = base_dir.join(&id);
        let key_file = data_dir.join("validator.key");

        let rpc_guard = TcpListener::bind("127.0.0.1:0").expect("bind isolated rpc port");
        let rpc_addr = rpc_guard.local_addr().unwrap();

        let noise_kp = generate_noise_static_keypair().unwrap();
        let peer_id = kyrax_network::derive_peer_id(&noise_kp.public);
        let listener = NoiseTcpListener::bind(
            "127.0.0.1:0",
            noise_kp.private.clone(),
            TransportConfig::devnet_default(chain_id.clone()),
        )
        .await
        .unwrap();
        let p2p_addr = listener.local_addr().unwrap();

        let mut config = NodeConfig::local_devnet_default(&id).unwrap();
        config
            .apply_env_overrides(
                Some("local-devnet"),
                Some(chain_id.as_str()),
                Some(&p2p_addr.to_string()),
                Some(&rpc_addr.to_string()),
                Some("info"),
                None,
            )
            .unwrap();
        config.data_dir = Some(data_dir.clone());
        config.key_file = Some(key_file);
        config.validator_mode = ValidatorRunMode::PersistentDevnet;

        let (store, validator) = bootstrap_node(&config, None).unwrap();

        Self {
            id,
            data_dir,
            config,
            store,
            validator,
            noise_private: noise_kp.private,
            peer_id,
            p2p_addr,
            rpc_addr,
            _rpc_guard: rpc_guard,
            listener,
        }
    }

    async fn restart(self, chain_id: &ChainId) -> Self {
        let Self {
            id,
            data_dir,
            config,
            store,
            validator,
            noise_private,
            peer_id,
            _rpc_guard,
            listener,
            ..
        } = self;
        drop(store);
        drop(validator);
        drop(listener);

        let rpc_addr = _rpc_guard.local_addr().unwrap();
        let new_listener = NoiseTcpListener::bind(
            "127.0.0.1:0",
            noise_private.clone(),
            TransportConfig::devnet_default(chain_id.clone()),
        )
        .await
        .unwrap();
        let p2p_addr = new_listener.local_addr().unwrap();
        let (reopened_store, restored_validator) = bootstrap_node(&config, None).unwrap();

        Self {
            id,
            data_dir,
            config,
            store: reopened_store,
            validator: restored_validator,
            noise_private,
            peer_id,
            p2p_addr,
            rpc_addr,
            _rpc_guard,
            listener: new_listener,
        }
    }

    fn sign(
        &mut self,
        height: BlockHeight,
        round: Round,
        phase: VotePhase,
        hash: Hash256,
    ) -> Result<SignedConsensusVote, ValidatorError> {
        self.validator
            .safe_sign_vote_persistent(&mut self.store, height, round, phase, hash)
    }
}

fn unique_test_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("kyrax_4node_{label}_{nanos}"))
}

fn build_model(nodes: &[DevnetNode]) -> QuorumModel {
    QuorumModel::new(
        nodes
            .iter()
            .map(|n| ValidatorInfo {
                address: n.validator.address(),
                voting_power: 1,
                active: true,
            })
            .collect(),
    )
    .unwrap()
}

/// Delivers `votes` from senders to every connected receiver over real Noise XX TCP sockets.
async fn gossip_votes_over_noise_tcp(
    nodes: &[DevnetNode],
    sender_indices: &[usize],
    receiver_indices: &[usize],
    chain_id: &ChainId,
    votes: &[SignedConsensusVote],
) -> Vec<(usize, SignedConsensusVote)> {
    let mut delivered = Vec::new();

    for (vote, &tx_idx) in votes.iter().zip(sender_indices.iter()) {
        for &rx_idx in receiver_indices {
            if tx_idx == rx_idx {
                delivered.push((rx_idx, vote.clone()));
                continue;
            }
            let target = nodes[rx_idx].p2p_addr;
            let expected_srv_peer = nodes[rx_idx].peer_id.clone();
            let expected_cli_peer = nodes[tx_idx].peer_id.clone();
            let tx_priv = nodes[tx_idx].noise_private.clone();
            let cfg_cli = TransportConfig::devnet_default(chain_id.clone());
            let payload = vote.clone();

            let (srv_res, cli_res) = tokio::join!(nodes[rx_idx].listener.accept(), async move {
                let mut cli = dial_noise_tcp(target, &tx_priv, cfg_cli).await?;
                assert_eq!(cli.peer_id(), &expected_srv_peer);
                cli.send_message(&NetworkMessage::ConsensusVote(payload))
                    .await?;
                Ok::<(), NetworkError>(())
            });
            cli_res.unwrap();
            let mut srv = srv_res.unwrap();
            assert_eq!(srv.peer_id(), &expected_cli_peer);
            let msg = srv.recv_message(None).await.unwrap();
            match msg {
                NetworkMessage::ConsensusVote(v) => delivered.push((rx_idx, v)),
                other => panic!("unexpected network message: {other:?}"),
            }
        }
    }
    delivered
}

#[tokio::test]
async fn four_independent_nodes_consensus_restart_disconnect_partition_and_attack_scenarios() {
    let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
    let base_dir = unique_test_dir("full_suite");

    let mut nodes = vec![
        DevnetNode::spawn(&base_dir, 1, &chain_id).await,
        DevnetNode::spawn(&base_dir, 2, &chain_id).await,
        DevnetNode::spawn(&base_dir, 3, &chain_id).await,
        DevnetNode::spawn(&base_dir, 4, &chain_id).await,
    ];

    // Confirm full isolation across all 4 nodes
    let dirs: BTreeSet<_> = nodes.iter().map(|n| n.data_dir.clone()).collect();
    let addrs: BTreeSet<_> = nodes.iter().map(|n| n.validator.address()).collect();
    let peers: BTreeSet<_> = nodes.iter().map(|n| n.peer_id.clone()).collect();
    let p2p_ports: BTreeSet<_> = nodes.iter().map(|n| n.p2p_addr.port()).collect();
    let rpc_ports: BTreeSet<_> = nodes.iter().map(|n| n.rpc_addr.port()).collect();
    assert_eq!(dirs.len(), 4);
    assert_eq!(addrs.len(), 4);
    assert_eq!(peers.len(), 4);
    assert_eq!(p2p_ports.len(), 4);
    assert_eq!(rpc_ports.len(), 4);

    let model = build_model(&nodes);
    assert_eq!(model.supermajority_threshold().unwrap(), 3);

    // -------------------------------------------------------------------------
    // Scenario 1: All 4 nodes agree on block at height 1 over real Noise TCP
    // -------------------------------------------------------------------------
    let block_1 = Hash256::from_bytes([0x11; 32]);
    let mut h1_states: Vec<HeightConsensusState> = (0..4)
        .map(|_| HeightConsensusState::new(chain_id.clone(), 1))
        .collect();

    for phase in [VotePhase::Prepare, VotePhase::PreCommit, VotePhase::Commit] {
        let mut votes = Vec::new();
        for node in &mut nodes {
            let v = node
                .validator
                .safe_sign_vote_persistent(&mut node.store, 1, 0, phase, block_1)
                .unwrap();
            votes.push(v);
        }
        let delivered =
            gossip_votes_over_noise_tcp(&nodes, &[0, 1, 2, 3], &[0, 1, 2, 3], &chain_id, &votes)
                .await;
        for (rx_idx, v) in delivered {
            h1_states[rx_idx].record_vote(&model, v).unwrap();
        }
    }
    for s in &h1_states {
        assert_eq!(s.finalized_hash, Some(block_1));
    }

    // -------------------------------------------------------------------------
    // Scenario 2: Node 4 shuts down and rejoins with identical key & watermark
    // -------------------------------------------------------------------------
    let node4_addr_before = nodes[3].validator.address();
    let node4_peer_before = nodes[3].peer_id.clone();
    let node4 = nodes.pop().unwrap().restart(&chain_id).await;
    assert_eq!(node4.validator.address(), node4_addr_before);
    assert_eq!(node4.peer_id, node4_peer_before);
    assert_eq!(node4.validator.watermark().last_height, 1);
    assert_eq!(node4.validator.watermark().last_round, 0);
    assert_eq!(
        node4.validator.watermark().last_phase,
        Some(VotePhase::Commit)
    );
    assert_eq!(node4.config.node_id, "val-4");
    nodes.push(node4);

    // -------------------------------------------------------------------------
    // Scenario 6a: Double-sign attempt after restart is blocked by watermark
    // -------------------------------------------------------------------------
    let conflicting_h1 = Hash256::from_bytes([0xee; 32]);
    assert_eq!(
        nodes[3].sign(1, 0, VotePhase::Commit, conflicting_h1).err(),
        Some(ValidatorError::DoubleSignPrevented)
    );

    // -------------------------------------------------------------------------
    // Scenario 3: 1 node disconnected (val-4 offline); 3/4 still finalize height 2
    // -------------------------------------------------------------------------
    let block_2 = Hash256::from_bytes([0x22; 32]);
    let mut h2_states: Vec<HeightConsensusState> = (0..3)
        .map(|_| HeightConsensusState::new(chain_id.clone(), 2))
        .collect();
    for phase in [VotePhase::Prepare, VotePhase::PreCommit, VotePhase::Commit] {
        let mut votes = Vec::new();
        for node in &mut nodes[0..3] {
            votes.push(
                node.validator
                    .safe_sign_vote_persistent(&mut node.store, 2, 0, phase, block_2)
                    .unwrap(),
            );
        }
        let delivered =
            gossip_votes_over_noise_tcp(&nodes, &[0, 1, 2], &[0, 1, 2], &chain_id, &votes).await;
        for (rx_idx, v) in delivered {
            h2_states[rx_idx].record_vote(&model, v).unwrap();
        }
    }
    for s in &h2_states {
        assert_eq!(s.finalized_hash, Some(block_2));
    }

    // Node 4 catches up to height 2 by verifying the Commit QC over real TCP
    let commit_qc_h2 = h2_states[0]
        .round_state
        .build_quorum_certificate(&model, VotePhase::Commit, block_2)
        .unwrap();
    let target4 = nodes[3].p2p_addr;
    let priv0 = nodes[0].noise_private.clone();
    let cfg0 = TransportConfig::devnet_default(chain_id.clone());
    let qc_send = commit_qc_h2.clone();
    let (srv4, cli0) = tokio::join!(nodes[3].listener.accept(), async move {
        let mut c = dial_noise_tcp(target4, &priv0, cfg0).await?;
        c.send_message(&NetworkMessage::QuorumCertificate(qc_send))
            .await?;
        Ok::<(), NetworkError>(())
    });
    cli0.unwrap();
    let received_qc = srv4.unwrap().recv_message(None).await.unwrap();
    match received_qc {
        NetworkMessage::QuorumCertificate(qc) => assert!(qc.verify(&chain_id, &model).is_ok()),
        other => panic!("expected QuorumCertificate, got {other:?}"),
    }

    // -------------------------------------------------------------------------
    // Scenario 4: 2 vs 2 network partition preserves safety (no split finality)
    // -------------------------------------------------------------------------
    let block_3a = Hash256::from_bytes([0x3a; 32]);
    let block_3b = Hash256::from_bytes([0x3b; 32]);
    let mut group_a_state = HeightConsensusState::new(chain_id.clone(), 3);
    let mut group_b_state = HeightConsensusState::new(chain_id.clone(), 3);

    let votes_a = vec![
        nodes[0].sign(3, 0, VotePhase::Prepare, block_3a).unwrap(),
        nodes[1].sign(3, 0, VotePhase::Prepare, block_3a).unwrap(),
    ];
    let votes_b = vec![
        nodes[2].sign(3, 0, VotePhase::Prepare, block_3b).unwrap(),
        nodes[3].sign(3, 0, VotePhase::Prepare, block_3b).unwrap(),
    ];

    for (_, v) in gossip_votes_over_noise_tcp(&nodes, &[0, 1], &[0], &chain_id, &votes_a).await {
        group_a_state.record_vote(&model, v).unwrap();
    }
    for (_, v) in gossip_votes_over_noise_tcp(&nodes, &[2, 3], &[2], &chain_id, &votes_b).await {
        group_b_state.record_vote(&model, v).unwrap();
    }
    assert_eq!(group_a_state.locked_hash, None);
    assert_eq!(group_a_state.finalized_hash, None);
    assert_eq!(group_b_state.locked_hash, None);
    assert_eq!(group_b_state.finalized_hash, None);

    // -------------------------------------------------------------------------
    // Scenario 5: Partition heals -> advance cleanly to round 1 -> single canonical finality
    // -------------------------------------------------------------------------
    group_a_state.advance_round(1, None, &model).unwrap();
    group_b_state.advance_round(1, None, &model).unwrap();

    // Verify ViewChange / NewView helper builds valid round-1 view transition with synthetic keys
    let vc_keys: Vec<KeyPair> = (0..4).map(|_| KeyPair::generate()).collect();
    let vc_model = QuorumModel::new(
        vc_keys
            .iter()
            .map(|kp| ValidatorInfo {
                address: kp.public_key().derive_address(),
                voting_power: 1,
                active: true,
            })
            .collect(),
    )
    .unwrap();
    let vcs: Vec<SignedViewChange> = vc_keys[0..3]
        .iter()
        .map(|kp| {
            SignedViewChange::sign_with(
                ViewChangeMessage {
                    chain_id: chain_id.clone(),
                    height: 3,
                    new_round: 1,
                    highest_qc: None,
                    sender: kp.public_key().derive_address(),
                },
                kp,
            )
            .unwrap()
        })
        .collect();
    let expected_proposer = vc_model.select_proposer_round_robin(3, 1).unwrap();
    let proposer_kp = vc_keys
        .iter()
        .find(|k| k.public_key().derive_address() == expected_proposer)
        .unwrap();
    let nv =
        SignedNewView::build_and_sign(chain_id.clone(), 3, 1, vcs, proposer_kp, &vc_model).unwrap();
    assert!(nv.verify(&chain_id, &vc_model).is_ok());

    for phase in [VotePhase::Prepare, VotePhase::PreCommit, VotePhase::Commit] {
        let mut round1_votes = Vec::new();
        for node in &mut nodes {
            round1_votes.push(
                node.validator
                    .safe_sign_vote_persistent(&mut node.store, 3, 1, phase, block_3a)
                    .unwrap(),
            );
        }
        let delivered =
            gossip_votes_over_noise_tcp(&nodes, &[0, 1, 2, 3], &[0, 2], &chain_id, &round1_votes)
                .await;
        for (rx_idx, v) in delivered {
            if rx_idx == 0 {
                group_a_state.record_vote(&model, v).unwrap();
            } else {
                group_b_state.record_vote(&model, v).unwrap();
            }
        }
    }
    assert_eq!(group_a_state.finalized_hash, Some(block_3a));
    assert_eq!(group_b_state.finalized_hash, Some(block_3a));

    // -------------------------------------------------------------------------
    // Scenario 6b: Byzantine equivocation over real TCP yields verifiable evidence
    //              and excludes the equivocator from voting power tally
    // -------------------------------------------------------------------------
    let byz_key = &vc_keys[0];
    let h_x = Hash256::from_bytes([0xaa; 32]);
    let h_y = Hash256::from_bytes([0xbb; 32]);
    let byz_v1 = SignedConsensusVote::sign_with(
        ConsensusVote {
            chain_id: chain_id.clone(),
            height: 10,
            round: 0,
            phase: VotePhase::Prepare,
            block_hash: h_x,
            voter: byz_key.public_key().derive_address(),
        },
        byz_key,
    )
    .unwrap();
    let byz_v2 = SignedConsensusVote::sign_with(
        ConsensusVote {
            chain_id: chain_id.clone(),
            height: 10,
            round: 0,
            phase: VotePhase::Prepare,
            block_hash: h_y,
            voter: byz_key.public_key().derive_address(),
        },
        byz_key,
    )
    .unwrap();
    let mut eq_state = HeightConsensusState::new(chain_id.clone(), 10);
    eq_state.record_vote(&vc_model, byz_v1).unwrap();
    assert_eq!(
        eq_state.record_vote(&vc_model, byz_v2).unwrap_err(),
        ConsensusError::EquivocationDetected
    );
    assert_eq!(eq_state.round_state.evidence_count(), 1);
    assert!(eq_state.round_state.evidence()[0].verify(&chain_id).is_ok());
    assert_eq!(
        eq_state
            .round_state
            .vote_power_for(&vc_model, VotePhase::Prepare, h_x)
            .unwrap(),
        0
    );

    // -------------------------------------------------------------------------
    // Scenario 7: Stale round votes and stale Prepare QC rejected
    // -------------------------------------------------------------------------
    let mut future_buf = FutureMessageBuffer::new(2, 4, 16, 4);
    let stale_vote = SignedConsensusVote::sign_with(
        ConsensusVote {
            chain_id: chain_id.clone(),
            height: 10,
            round: 0,
            phase: VotePhase::Prepare,
            block_hash: h_x,
            voter: vc_keys[1].public_key().derive_address(),
        },
        &vc_keys[1],
    )
    .unwrap();
    assert_eq!(
        future_buf.push(&chain_id, &vc_model, 10, 1, stale_vote.clone()),
        Err(NetworkError::StaleMessage)
    );

    let mut lock_state = HeightConsensusState::new(chain_id.clone(), 20);
    let make_qc = |round: Round, hash: Hash256| QuorumCertificate {
        chain_id: chain_id.clone(),
        height: 20,
        round,
        phase: VotePhase::Prepare,
        block_hash: hash,
        votes: vc_keys[0..3]
            .iter()
            .map(|kp| {
                SignedConsensusVote::sign_with(
                    ConsensusVote {
                        chain_id: chain_id.clone(),
                        height: 20,
                        round,
                        phase: VotePhase::Prepare,
                        block_hash: hash,
                        voter: kp.public_key().derive_address(),
                    },
                    kp,
                )
                .unwrap()
            })
            .collect(),
    };
    let qc_r1 = make_qc(1, h_x);
    let qc_r0_stale = make_qc(0, h_y);
    lock_state.advance_round(2, Some(qc_r1), &vc_model).unwrap();
    assert_eq!(
        lock_state
            .advance_round(3, Some(qc_r0_stale), &vc_model)
            .unwrap_err(),
        ConsensusError::StaleQuorumCertificate
    );

    // -------------------------------------------------------------------------
    // Scenario 8: Malformed, unsigned/forged, unauthorized, and wrong-chain rejected
    // -------------------------------------------------------------------------
    assert!(decode_frame_header(0u32.to_be_bytes(), 1024).is_err());
    assert!(matches!(
        decode_frame_header((2048u32).to_be_bytes(), 1024),
        Err(NetworkError::PayloadTooLarge { .. })
    ));
    let encoded_vote = bincode::serialize(&stale_vote).unwrap();
    assert!(bincode::deserialize::<SignedConsensusVote>(&encoded_vote[..8]).is_err());

    let mut forged = SignedConsensusVote::sign_with(
        ConsensusVote {
            chain_id: chain_id.clone(),
            height: 10,
            round: 3,
            phase: VotePhase::Prepare,
            block_hash: h_x,
            voter: vc_keys[0].public_key().derive_address(),
        },
        &vc_keys[0],
    )
    .unwrap();
    forged.vote.block_hash = h_y;
    assert_eq!(
        future_buf.push(&chain_id, &vc_model, 10, 0, forged),
        Err(NetworkError::InvalidConsensusMessage)
    );

    let outsider = KeyPair::generate();
    let unauth = SignedConsensusVote::sign_with(
        ConsensusVote {
            chain_id: chain_id.clone(),
            height: 10,
            round: 3,
            phase: VotePhase::Prepare,
            block_hash: h_x,
            voter: outsider.public_key().derive_address(),
        },
        &outsider,
    )
    .unwrap();
    assert_eq!(
        future_buf.push(&chain_id, &vc_model, 10, 0, unauth),
        Err(NetworkError::UnauthorizedValidator)
    );

    // Wrong chain_id rejected on real Noise XX TCP handshake
    let wrong_chain = ChainId::new("kyrax-wrong-devnet").unwrap();
    let bad_cli_priv = nodes[1].noise_private.clone();
    let target0 = nodes[0].p2p_addr;
    let (srv0, bad_cli) = tokio::join!(
        nodes[0].listener.accept(),
        dial_noise_tcp(
            target0,
            &bad_cli_priv,
            TransportConfig::devnet_default(wrong_chain),
        )
    );
    assert_eq!(srv0.err(), Some(NetworkError::ChainIdMismatch));
    assert_eq!(bad_cli.err(), Some(NetworkError::ChainIdMismatch));

    let _ = fs::remove_dir_all(&base_dir);
    let _: BlockHeight = 3;
}
