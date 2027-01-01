//! # kyrax-node::block_executor
//!
//! Deterministic block assembly and pre-vote validation boundary for KYX-001C.
//! Wires `kyrax-execution` and `kyrax-ledger` into `kyrax-node` runtime code.

use kyrax_core::{Block, BlockHeader, CoreError, SignedTransaction, MAX_BLOCK_TXS};
use kyrax_execution::{DeterministicState, ExecutionError, ExecutionReceipt};
use kyrax_ledger::{
    compute_merkle_root, validate_block_continuity, LedgerError, SUPPORTED_BLOCK_HEADER_VERSION,
};
use kyrax_types::{Address, BlockHeight, ChainId, Hash256, Round, TimestampMs};
use thiserror::Error;

/// Inputs needed to assemble a canonical candidate block proposal.
#[derive(Clone, Debug)]
pub struct BlockBuildParams {
    pub chain_id: ChainId,
    pub parent_hash: Hash256,
    pub parent_height: BlockHeight,
    pub round: Round,
    pub timestamp_ms: TimestampMs,
    pub proposer: Address,
}

/// Output of executing a block against a staged copy of parent state.
#[derive(Clone)]
pub struct ExecutedBlock {
    pub block: Block,
    pub header_hash: Hash256,
    pub next_state: DeterministicState,
    pub receipts: Vec<ExecutionReceipt>,
}

/// Errors produced when building or validating an executable block.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum BlockExecutionError {
    #[error("ledger validation failed: {0}")]
    Ledger(#[from] LedgerError),
    #[error("core error: {0}")]
    Core(#[from] CoreError),
    #[error("chain id mismatch: expected '{expected}', got '{actual}'")]
    ChainIdMismatch { expected: String, actual: String },
    #[error("block exceeds max transaction limit ({max}), got {actual}")]
    TooManyTransactions { max: usize, actual: usize },
    #[error("transaction at index {index} failed execution: {source}")]
    InvalidTransaction {
        index: usize,
        #[source]
        source: ExecutionError,
    },
    #[error("state root mismatch: header={header}, computed={computed}")]
    StateRootMismatch { header: Hash256, computed: Hash256 },
    #[error("block height overflow")]
    HeightOverflow,
}

/// Builds a canonical candidate block from `candidates` using a staged clone of `parent_state`.
/// Invalid candidate transactions are skipped so every transaction committed in the resulting
/// block is guaranteed to succeed deterministically.
pub fn build_candidate_block(
    params: BlockBuildParams,
    parent_state: &DeterministicState,
    candidates: Vec<SignedTransaction>,
) -> Result<ExecutedBlock, BlockExecutionError> {
    if let Some(expected) = &parent_state.chain_id {
        if expected != &params.chain_id {
            return Err(BlockExecutionError::ChainIdMismatch {
                expected: expected.as_str().to_string(),
                actual: params.chain_id.as_str().to_string(),
            });
        }
    }

    let height = params
        .parent_height
        .checked_add(1)
        .ok_or(BlockExecutionError::HeightOverflow)?;

    let mut staged = parent_state.clone();
    let mut included = Vec::new();
    let mut tx_hashes = Vec::new();
    let mut receipts = Vec::new();

    for tx in candidates {
        if included.len() >= MAX_BLOCK_TXS {
            break;
        }
        let tx_hash = tx.tx_hash()?;
        if staged.apply_transaction(&tx).is_ok() {
            included.push(tx);
            tx_hashes.push(tx_hash);
            receipts.push(ExecutionReceipt {
                tx_hash,
                success: true,
                error: None,
            });
        }
    }

    let header = BlockHeader {
        version: SUPPORTED_BLOCK_HEADER_VERSION,
        chain_id: params.chain_id,
        height,
        round: params.round,
        timestamp_ms: params.timestamp_ms,
        parent_hash: params.parent_hash,
        transactions_root: compute_merkle_root(&tx_hashes),
        state_root: staged.state_root(),
        proposer: params.proposer,
    };
    let header_hash = header.hash()?;
    let block = Block {
        header,
        transactions: included,
    };

    Ok(ExecutedBlock {
        block,
        header_hash,
        next_state: staged,
        receipts,
    })
}

/// Validates a received candidate block before voting and returns the resulting staged state.
/// Rejects the block if continuity, `chain_id`, any transaction execution, or `state_root` fails.
pub fn validate_and_execute_block(
    expected_chain_id: &ChainId,
    parent_hash: Hash256,
    parent_height: BlockHeight,
    parent_state: &DeterministicState,
    candidate: &Block,
) -> Result<ExecutedBlock, BlockExecutionError> {
    if &candidate.header.chain_id != expected_chain_id {
        return Err(BlockExecutionError::ChainIdMismatch {
            expected: expected_chain_id.as_str().to_string(),
            actual: candidate.header.chain_id.as_str().to_string(),
        });
    }
    if candidate.transactions.len() > MAX_BLOCK_TXS {
        return Err(BlockExecutionError::TooManyTransactions {
            max: MAX_BLOCK_TXS,
            actual: candidate.transactions.len(),
        });
    }

    validate_block_continuity(parent_hash, parent_height, candidate)?;

    let mut staged = parent_state.clone();
    let mut receipts = Vec::with_capacity(candidate.transactions.len());
    for (index, tx) in candidate.transactions.iter().enumerate() {
        let tx_hash = tx.tx_hash()?;
        staged
            .apply_transaction(tx)
            .map_err(|source| BlockExecutionError::InvalidTransaction { index, source })?;
        receipts.push(ExecutionReceipt {
            tx_hash,
            success: true,
            error: None,
        });
    }

    let computed_root = staged.state_root();
    if candidate.header.state_root != computed_root {
        return Err(BlockExecutionError::StateRootMismatch {
            header: candidate.header.state_root,
            computed: computed_root,
        });
    }

    let header_hash = candidate.header.hash()?;
    Ok(ExecutedBlock {
        block: candidate.clone(),
        header_hash,
        next_state: staged,
        receipts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyrax_core::TransactionPayload;
    use kyrax_cryptography::KeyPair;
    use kyrax_execution::AccountState;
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

    fn genesis_with_balance(addr: Address, balance: BaseUnit) -> DeterministicState {
        let mut state = DeterministicState::with_chain_id(test_chain_id());
        state
            .accounts
            .insert(addr, AccountState { balance, nonce: 0 });
        state
    }

    #[test]
    fn builds_and_validates_block_with_identical_roots() {
        let alice = KeyPair::generate();
        let bob = KeyPair::generate();
        let alice_addr = alice.public_key().derive_address();
        let bob_addr = bob.public_key().derive_address();
        let parent_state = genesis_with_balance(alice_addr, 1_000);
        let parent_hash = Hash256::from_bytes([0x11; 32]);

        let valid = signed_tx(&alice, bob_addr, 200, 5, 0);
        let invalid = signed_tx(&alice, bob_addr, 9_999, 1, 1);

        let params = BlockBuildParams {
            chain_id: test_chain_id(),
            parent_hash,
            parent_height: 0,
            round: 0,
            timestamp_ms: 1_760_000_000_000,
            proposer: alice_addr,
        };

        let built = build_candidate_block(params, &parent_state, vec![valid, invalid]).unwrap();
        assert_eq!(built.block.transactions.len(), 1);
        assert_eq!(built.block.header.height, 1);
        assert_eq!(
            built.next_state.accounts.get(&alice_addr).unwrap().balance,
            795
        );
        assert_eq!(
            built.next_state.accounts.get(&bob_addr).unwrap().balance,
            200
        );

        let validated = validate_and_execute_block(
            &test_chain_id(),
            parent_hash,
            0,
            &parent_state,
            &built.block,
        )
        .unwrap();
        assert_eq!(validated.header_hash, built.header_hash);
        assert_eq!(
            validated.next_state.state_root(),
            built.next_state.state_root()
        );
    }

    #[test]
    fn rejects_tampered_state_root() {
        let alice = KeyPair::generate();
        let bob = KeyPair::generate();
        let alice_addr = alice.public_key().derive_address();
        let bob_addr = bob.public_key().derive_address();
        let parent_state = genesis_with_balance(alice_addr, 500);
        let parent_hash = Hash256::from_bytes([0x22; 32]);

        let params = BlockBuildParams {
            chain_id: test_chain_id(),
            parent_hash,
            parent_height: 5,
            round: 1,
            timestamp_ms: 1_760_000_001_000,
            proposer: alice_addr,
        };
        let mut built = build_candidate_block(
            params,
            &parent_state,
            vec![signed_tx(&alice, bob_addr, 10, 1, 0)],
        )
        .unwrap();
        built.block.header.state_root = Hash256::from_bytes([0xff; 32]);

        let err = validate_and_execute_block(
            &test_chain_id(),
            parent_hash,
            5,
            &parent_state,
            &built.block,
        )
        .err()
        .unwrap();
        assert!(matches!(err, BlockExecutionError::StateRootMismatch { .. }));
    }

    #[test]
    fn rejects_block_containing_invalid_transaction() {
        let alice = KeyPair::generate();
        let bob = KeyPair::generate();
        let alice_addr = alice.public_key().derive_address();
        let bob_addr = bob.public_key().derive_address();
        let parent_state = genesis_with_balance(alice_addr, 10);
        let parent_hash = Hash256::from_bytes([0x33; 32]);

        let bad_tx = signed_tx(&alice, bob_addr, 500, 1, 0);
        let tx_root = compute_merkle_root(&[bad_tx.tx_hash().unwrap()]);
        let block = Block {
            header: BlockHeader {
                version: SUPPORTED_BLOCK_HEADER_VERSION,
                chain_id: test_chain_id(),
                height: 1,
                round: 0,
                timestamp_ms: 1_760_000_002_000,
                parent_hash,
                transactions_root: tx_root,
                state_root: Hash256::ZERO,
                proposer: alice_addr,
            },
            transactions: vec![bad_tx],
        };

        let err =
            validate_and_execute_block(&test_chain_id(), parent_hash, 0, &parent_state, &block)
                .err()
                .unwrap();
        assert!(matches!(
            err,
            BlockExecutionError::InvalidTransaction { index: 0, .. }
        ));
    }
}
