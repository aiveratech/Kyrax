//! Integration tests verifying KYX-001 live execution, mempool ordering,
//! atomic `AtomicFileStorage` persistence, and fail-closed restart recovery.

use kyrax_core::{SignedTransaction, TransactionPayload};
use kyrax_cryptography::KeyPair;
use kyrax_execution::{AccountState, DeterministicState};
use kyrax_node::block_executor::{
    build_candidate_block, validate_and_execute_block, BlockBuildParams, BlockExecutionError,
};
use kyrax_node::mempool::{MempoolConfig, TransactionPool};
use kyrax_node::state_store::{block_state_batch_ops, recover_and_verify_state};
use kyrax_storage::{AtomicFileStorage, StorageBackend};
use kyrax_types::{Address, BaseUnit, ChainId, Hash256};
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

fn test_chain_id() -> ChainId {
    ChainId::new("kyrax-local-devnet-0").unwrap()
}

fn signed_tx(
    sender: &KeyPair,
    recipient: Address,
    amount: BaseUnit,
    fee_unit: BaseUnit,
    nonce: u64,
) -> SignedTransaction {
    let payload = TransactionPayload {
        chain_id: test_chain_id(),
        sender: sender.public_key().derive_address(),
        recipient,
        amount,
        fee_unit,
        nonce,
        memo: b"kyx-001f".to_vec(),
    };
    let digest = payload.signing_digest().unwrap();
    SignedTransaction {
        payload,
        sender_public_key: sender.public_key(),
        signature: sender.sign(digest.as_bytes()),
    }
}

fn temp_store_path(label: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("kyrax_live_exec_{label}_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir.join("node_state.stg")
}

#[test]
fn four_validators_agree_on_transfer_roots_and_recover_from_disk() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let alice_addr = alice.public_key().derive_address();
    let bob_addr = bob.public_key().derive_address();
    let chain_id = test_chain_id();
    let genesis_hash = Hash256::from_bytes([0x42; 32]);

    let mut genesis = DeterministicState::with_chain_id(chain_id.clone());
    genesis.accounts.insert(
        alice_addr,
        AccountState {
            balance: 1_000,
            nonce: 0,
        },
    );

    // 1. Mempool admission and deterministic selection
    let mut mempool = TransactionPool::new(MempoolConfig::new(chain_id.clone()));
    let tx0 = signed_tx(&alice, bob_addr, 250, 5, 0);
    let tx1 = signed_tx(&alice, bob_addr, 100, 2, 1);
    let h0 = mempool.insert(tx0).unwrap();
    let h1 = mempool.insert(tx1).unwrap();
    assert_eq!(mempool.len(), 2);

    // 2. Proposer builds canonical block 1
    let built = build_candidate_block(
        BlockBuildParams {
            chain_id: chain_id.clone(),
            parent_hash: genesis_hash,
            parent_height: 0,
            round: 0,
            timestamp_ms: 1_760_000_000_000,
            proposer: alice_addr,
        },
        &genesis,
        mempool.select_for_block(10),
    )
    .unwrap();
    assert_eq!(built.block.transactions.len(), 2);

    // 3. Four independent validators validate and reach identical hashes and roots
    for _ in 0..4 {
        let verified =
            validate_and_execute_block(&chain_id, genesis_hash, 0, &genesis, &built.block).unwrap();
        assert_eq!(verified.header_hash, built.header_hash);
        assert_eq!(
            verified.next_state.state_root(),
            built.next_state.state_root()
        );
    }

    // 4. Tampered state_root is rejected before voting
    let mut tampered = built.block.clone();
    tampered.header.state_root = Hash256::from_bytes([0xff; 32]);
    let err = validate_and_execute_block(&chain_id, genesis_hash, 0, &genesis, &tampered)
        .err()
        .unwrap();
    assert!(matches!(err, BlockExecutionError::StateRootMismatch { .. }));

    // 5. Persist atomically on disk using AtomicFileStorage (exec_body: namespace)
    let store_path = temp_store_path("four_val");
    {
        let mut store = AtomicFileStorage::open(&store_path).unwrap();
        let ops = block_state_batch_ops(&built.block, &built.next_state).unwrap();
        store.apply_batch(ops).unwrap();
    }

    // 6. Post-commit mempool cleanup
    assert_eq!(mempool.remove_committed(&[h0, h1]), 2);
    assert!(mempool.is_empty());

    // 7. Reopen from disk (simulated restart) and verify full replay
    let reopened = AtomicFileStorage::open(&store_path).unwrap();
    let (height, tip_hash, recovered) =
        recover_and_verify_state(&reopened, &chain_id, genesis_hash, &genesis).unwrap();
    assert_eq!(height, 1);
    assert_eq!(tip_hash, built.header_hash);
    assert_eq!(recovered.accounts.get(&alice_addr).unwrap().balance, 643);
    assert_eq!(recovered.accounts.get(&alice_addr).unwrap().nonce, 2);
    assert_eq!(recovered.accounts.get(&bob_addr).unwrap().balance, 350);

    let _ = fs::remove_dir_all(store_path.parent().unwrap());
}
