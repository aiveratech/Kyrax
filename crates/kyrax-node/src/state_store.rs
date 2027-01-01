//! # kyrax-node::state_store
//!
//! Atomic block-body and execution-state persistence for KYX-001D.
//! Persists canonical `Block` bodies, account snapshots, and metadata in a single
//! `StorageBackend::apply_batch` call and verifies full continuity on restart.

use crate::block_executor::{validate_and_execute_block, BlockExecutionError};
use kyrax_core::Block;
use kyrax_execution::{AccountState, DeterministicState};
use kyrax_storage::{
    BatchOp, StorageBackend, StorageError, StorageNamespace, LATEST_HEIGHT_KEY,
    LATEST_STATE_ROOT_KEY,
};
use kyrax_types::{Address, BlockHeight, ChainId, Hash256};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

/// Storage key holding the serialized account snapshot map at the latest finalized tip.
pub const EXECUTION_ACCOUNTS_KEY: &[u8] = b"exec:accounts_v1";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct PersistedAccounts {
    accounts: BTreeMap<Address, AccountState>,
}

/// Errors produced by atomic block/state persistence or recovery verification.
#[derive(Debug, Error)]
pub enum StateStoreError {
    #[error("storage error: {0}")]
    Storage(#[from] StorageError),
    #[error("serialization error: {0}")]
    Serialization(String),
    #[error("corrupted metadata key '{0}'")]
    CorruptedMetadata(&'static str),
    #[error("missing finalized block body at height {0}")]
    MissingBlockBody(BlockHeight),
    #[error("block recovery validation failed at height {height}: {source}")]
    RecoveryValidation {
        height: BlockHeight,
        #[source]
        source: BlockExecutionError,
    },
    #[error("recovered state root mismatch: persisted={persisted}, replayed={replayed}")]
    StateRootMismatch {
        persisted: Hash256,
        replayed: Hash256,
    },
}

fn block_key(height: BlockHeight) -> Vec<u8> {
    let mut key = Vec::with_capacity(18);
    key.extend_from_slice(b"exec_body:");
    key.extend_from_slice(&height.to_be_bytes());
    key
}

/// Atomically persists a finalized canonical block body, updated account state, and tip metadata.
/// Builds atomic `BatchOp` entries for a finalized canonical block body, account snapshot,
/// and tip metadata so callers can merge them with consensus/watermark writes in one batch.
pub fn block_state_batch_ops(
    block: &Block,
    next_state: &DeterministicState,
) -> Result<Vec<BatchOp>, StateStoreError> {
    let block_bytes =
        bincode::serialize(block).map_err(|e| StateStoreError::Serialization(e.to_string()))?;
    let snapshot = PersistedAccounts {
        accounts: next_state.accounts.clone(),
    };
    let accounts_bytes =
        bincode::serialize(&snapshot).map_err(|e| StateStoreError::Serialization(e.to_string()))?;
    let state_root = next_state.state_root();

    Ok(vec![
        BatchOp::Put {
            namespace: StorageNamespace::Blocks,
            key: block_key(block.header.height),
            value: block_bytes,
        },
        BatchOp::Put {
            namespace: StorageNamespace::AccountState,
            key: EXECUTION_ACCOUNTS_KEY.to_vec(),
            value: accounts_bytes,
        },
        BatchOp::Put {
            namespace: StorageNamespace::Metadata,
            key: LATEST_HEIGHT_KEY.to_vec(),
            value: block.header.height.to_le_bytes().to_vec(),
        },
        BatchOp::Put {
            namespace: StorageNamespace::Metadata,
            key: LATEST_STATE_ROOT_KEY.to_vec(),
            value: state_root.as_bytes().to_vec(),
        },
    ])
}

/// Atomically persists a finalized canonical block body, updated account state, and tip metadata.
pub fn persist_finalized_block(
    store: &mut dyn StorageBackend,
    block: &Block,
    next_state: &DeterministicState,
) -> Result<(), StateStoreError> {
    let ops = block_state_batch_ops(block, next_state)?;
    store.apply_batch(ops)?;
    Ok(())
}

/// Loads a persisted canonical block body at `height`.
pub fn load_block(
    store: &dyn StorageBackend,
    height: BlockHeight,
) -> Result<Option<Block>, StateStoreError> {
    let Some(bytes) = store.get(StorageNamespace::Blocks, &block_key(height))? else {
        return Ok(None);
    };
    let block: Block =
        bincode::deserialize(&bytes).map_err(|e| StateStoreError::Serialization(e.to_string()))?;
    Ok(Some(block))
}

/// Replays every persisted block from height `1..=latest_height` against `genesis_state`
/// and fails closed if any block body is missing or any transaction/root commitment mismatches.
pub fn recover_and_verify_state(
    store: &dyn StorageBackend,
    chain_id: &ChainId,
    genesis_parent_hash: Hash256,
    genesis_state: &DeterministicState,
) -> Result<(BlockHeight, Hash256, DeterministicState), StateStoreError> {
    let latest_height = match store.get(StorageNamespace::Metadata, LATEST_HEIGHT_KEY)? {
        Some(bytes) => {
            let arr: [u8; 8] = bytes
                .try_into()
                .map_err(|_| StateStoreError::CorruptedMetadata("meta:latest_height"))?;
            u64::from_le_bytes(arr)
        }
        None => return Ok((0, genesis_parent_hash, genesis_state.clone())),
    };

    let mut current_hash = genesis_parent_hash;
    let mut current_state = genesis_state.clone();

    for height in 1..=latest_height {
        let block = load_block(store, height)?.ok_or(StateStoreError::MissingBlockBody(height))?;
        let executed =
            validate_and_execute_block(chain_id, current_hash, height - 1, &current_state, &block)
                .map_err(|source| StateStoreError::RecoveryValidation { height, source })?;
        current_hash = executed.header_hash;
        current_state = executed.next_state;
    }

    let replayed_root = current_state.state_root();
    if let Some(root_bytes) = store.get(StorageNamespace::Metadata, LATEST_STATE_ROOT_KEY)? {
        let arr: [u8; 32] = root_bytes
            .try_into()
            .map_err(|_| StateStoreError::CorruptedMetadata("meta:latest_state_root"))?;
        let persisted_root = Hash256::from_bytes(arr);
        if persisted_root != replayed_root {
            return Err(StateStoreError::StateRootMismatch {
                persisted: persisted_root,
                replayed: replayed_root,
            });
        }
    }

    if let Some(acct_bytes) = store.get(StorageNamespace::AccountState, EXECUTION_ACCOUNTS_KEY)? {
        let snapshot: PersistedAccounts = bincode::deserialize(&acct_bytes)
            .map_err(|e| StateStoreError::Serialization(e.to_string()))?;
        let mut snapshot_state = DeterministicState::with_chain_id(chain_id.clone());
        snapshot_state.fee_collector = genesis_state.fee_collector;
        snapshot_state.accounts = snapshot.accounts;
        let snapshot_root = snapshot_state.state_root();
        if snapshot_root != replayed_root {
            return Err(StateStoreError::StateRootMismatch {
                persisted: snapshot_root,
                replayed: replayed_root,
            });
        }
    }

    Ok((latest_height, current_hash, current_state))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block_executor::{build_candidate_block, BlockBuildParams};
    use kyrax_core::{SignedTransaction, TransactionPayload};
    use kyrax_cryptography::KeyPair;
    use kyrax_storage::InMemoryStorage;
    use kyrax_types::BaseUnit;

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
            memo: Vec::new(),
        };
        let digest = payload.signing_digest().unwrap();
        SignedTransaction {
            payload,
            sender_public_key: sender.public_key(),
            signature: sender.sign(digest.as_bytes()),
        }
    }

    #[test]
    fn persists_and_recovers_multi_block_chain() {
        let alice = KeyPair::generate();
        let bob = KeyPair::generate();
        let alice_addr = alice.public_key().derive_address();
        let bob_addr = bob.public_key().derive_address();
        let mut genesis = DeterministicState::with_chain_id(test_chain_id());
        genesis.accounts.insert(
            alice_addr,
            AccountState {
                balance: 1_000,
                nonce: 0,
            },
        );

        let mut store = InMemoryStorage::default();
        let genesis_hash = Hash256::from_bytes([0x01; 32]);

        let b1 = build_candidate_block(
            BlockBuildParams {
                chain_id: test_chain_id(),
                parent_hash: genesis_hash,
                parent_height: 0,
                round: 0,
                timestamp_ms: 1_760_000_000_000,
                proposer: alice_addr,
            },
            &genesis,
            vec![signed_tx(&alice, bob_addr, 200, 5, 0)],
        )
        .unwrap();
        persist_finalized_block(&mut store, &b1.block, &b1.next_state).unwrap();

        let b2 = build_candidate_block(
            BlockBuildParams {
                chain_id: test_chain_id(),
                parent_hash: b1.header_hash,
                parent_height: 1,
                round: 0,
                timestamp_ms: 1_760_000_001_000,
                proposer: bob_addr,
            },
            &b1.next_state,
            vec![signed_tx(&bob, alice_addr, 50, 2, 0)],
        )
        .unwrap();
        persist_finalized_block(&mut store, &b2.block, &b2.next_state).unwrap();

        let (height, tip_hash, state) =
            recover_and_verify_state(&store, &test_chain_id(), genesis_hash, &genesis).unwrap();
        assert_eq!(height, 2);
        assert_eq!(tip_hash, b2.header_hash);
        assert_eq!(state.accounts.get(&alice_addr).unwrap().balance, 845);
        assert_eq!(state.accounts.get(&bob_addr).unwrap().balance, 148);
    }

    #[test]
    fn recovery_fails_closed_on_missing_block_body() {
        let mut store = InMemoryStorage::default();
        let genesis = DeterministicState::with_chain_id(test_chain_id());
        store
            .apply_batch(vec![BatchOp::Put {
                namespace: StorageNamespace::Metadata,
                key: LATEST_HEIGHT_KEY.to_vec(),
                value: 1u64.to_le_bytes().to_vec(),
            }])
            .unwrap();

        let err = recover_and_verify_state(&store, &test_chain_id(), Hash256::ZERO, &genesis)
            .unwrap_err();
        assert!(matches!(err, StateStoreError::MissingBlockBody(1)));
    }
}
