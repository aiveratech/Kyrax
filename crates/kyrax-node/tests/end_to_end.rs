//! End-to-end integration test exercising the KYRAX Phase 1–7 stack across crates:
//! cryptography -> core -> execution -> ledger -> consensus::sim -> storage -> node::GenesisConfig.
//!
//! Run in CI or local Rust 1.80+:
//!   cargo test -p kyrax-node --test end_to_end

use kyrax_consensus::{sim::run_height_simulation, QuorumModel, ValidatorInfo};
use kyrax_core::{Block, BlockHeader, SignedTransaction, TransactionPayload};
use kyrax_cryptography::KeyPair;
use kyrax_execution::{AccountState, DeterministicState};
use kyrax_ledger::{
    compute_merkle_root, generate_merkle_proof, validate_block_continuity, verify_merkle_proof,
};
use kyrax_node::{GenesisConfig, GenesisValidator};
use kyrax_storage::{InMemoryStorage, StorageBackend};
use kyrax_types::{ChainId, Hash256};

#[test]
fn full_stack_tx_block_merkle_consensus_and_storage_pipeline() {
    let chain_id = ChainId::new("kyrax-local-devnet-0").expect("valid chain id");

    // 1. Validate 4-validator BFT genesis template
    let genesis = GenesisConfig {
        chain_id: chain_id.as_str().to_string(),
        target_block_time_ms: 2400,
        validators: (0..4)
            .map(|i| GenesisValidator {
                id: format!("val-{i}"),
                address: format!("kyx1_{i:064x}"),
                voting_power: 100,
            })
            .collect(),
    };
    genesis
        .validate()
        .expect("4-validator genesis must be valid");

    // 2. Build and sign a transfer transaction using audited Ed25519
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let alice_addr = alice.public_key().derive_address();
    let bob_addr = bob.public_key().derive_address();

    let payload = TransactionPayload {
        chain_id: chain_id.clone(),
        sender: alice_addr,
        recipient: bob_addr,
        amount: 200,
        fee_unit: 5,
        nonce: 0,
        memo: b"e2e-devnet-test".to_vec(),
    };
    let digest = payload.signing_digest().expect("digest");
    let tx = SignedTransaction {
        payload,
        sender_public_key: alice.public_key(),
        signature: alice.sign(digest.as_bytes()),
    };
    let tx_hash = tx.tx_hash().expect("tx hash");

    // 3. Apply transaction deterministically (plus replay check)
    let mut state = DeterministicState::with_chain_id(chain_id.clone());
    state.accounts.insert(
        alice_addr,
        AccountState {
            balance: 1000,
            nonce: 0,
        },
    );
    let summary = state.apply_block_transactions(&[tx.clone(), tx.clone()]);
    assert_eq!(summary.applied_count, 1);
    assert_eq!(summary.rejected_count, 1); // duplicate nonce rejected

    // 4. Commit transaction Merkle root & verify inclusion proof
    let leaves = vec![tx_hash];
    let tx_root = compute_merkle_root(&leaves);
    let proof = generate_merkle_proof(&leaves, 0).expect("proof");
    assert!(verify_merkle_proof(&proof, &tx_root));

    // 5. Construct block and verify continuity against genesis parent
    let parent_hash = Hash256::from_bytes([0x01; 32]);
    let block = Block {
        header: BlockHeader {
            version: 1,
            chain_id,
            height: 1,
            round: 0,
            timestamp_ms: 1_760_000_000_000,
            parent_hash,
            transactions_root: tx_root,
            state_root: summary.state_root,
            proposer: alice_addr,
        },
        transactions: vec![tx],
    };
    validate_block_continuity(parent_hash, 0, &block).expect("valid block continuity");
    let block_hash = block.header.hash().expect("block hash");

    // 6. Simulate consensus finality under 1 Byzantine equivocating validator (n=4, f=1)
    let validator_keys: Vec<KeyPair> = (0..4).map(|_| KeyPair::generate()).collect();
    let quorum_model = QuorumModel::new(
        validator_keys
            .iter()
            .map(|kp| ValidatorInfo {
                address: kp.public_key().derive_address(),
                voting_power: 100,
                active: true,
            })
            .collect(),
    )
    .expect("valid quorum model");
    let conflict = Hash256::from_bytes([0xff; 32]);
    let sim = run_height_simulation(
        &block.header.chain_id,
        &quorum_model,
        &validator_keys,
        1,
        0,
        block_hash,
        conflict,
        0,
        1,
    )
    .expect("simulation succeeds");
    assert_eq!(sim.finalized_hash, Some(block_hash));
    assert!(sim.safety_invariant_held);
    assert!(sim.equivocation_evidence_count >= 1);

    // 7. Persist finalized metadata atomically in StorageBackend
    let mut store = InMemoryStorage::default();
    store
        .put_block_meta(block.header.height, *summary.state_root.as_bytes())
        .expect("meta write");
    assert_eq!(store.get_latest_height().expect("meta read"), Some(1));
}
