//! # kyrax-execution
//!
//! Deterministic state transition execution.
//! Identical valid input sets MUST produce bit-for-bit identical output state roots across nodes.
//! Smart contract VM compatibility (EVM vs WASM vs native) is deferred to a later research phase.

use kyrax_core::SignedTransaction;
use kyrax_cryptography::sha256_domain;
use kyrax_types::{Address, BaseUnit, ChainId, Hash256, Nonce};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

/// Deterministic account record.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountState {
    pub balance: BaseUnit,
    pub nonce: Nonce,
}

/// Output summary of executing one ordered transaction batch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionReceipt {
    pub tx_hash: Hash256,
    pub success: bool,
    pub error: Option<String>,
}

/// Result of executing a full ordered transaction list deterministically.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockExecutionSummary {
    pub receipts: Vec<ExecutionReceipt>,
    pub applied_count: usize,
    pub rejected_count: usize,
    pub state_root: Hash256,
}

/// Ordered state snapshot using `BTreeMap` to guarantee canonical iteration order.
#[derive(Clone, Debug, Default)]
pub struct DeterministicState {
    pub chain_id: Option<ChainId>,
    pub accounts: BTreeMap<Address, AccountState>,
}

impl DeterministicState {
    pub fn with_chain_id(chain_id: ChainId) -> Self {
        Self {
            chain_id: Some(chain_id),
            accounts: BTreeMap::new(),
        }
    }

    pub fn apply_transaction(&mut self, tx: &SignedTransaction) -> Result<(), ExecutionError> {
        tx.verify_signature_and_sender()
            .map_err(|e| ExecutionError::InvalidTransaction(e.to_string()))?;

        if self
            .chain_id
            .as_ref()
            .is_some_and(|expected_chain| &tx.payload.chain_id != expected_chain)
        {
            return Err(ExecutionError::ChainIdMismatch);
        }

        let sender_acct = self.accounts.get(&tx.payload.sender);
        let sender_nonce = sender_acct.map_or(0, |a| a.nonce);
        let sender_balance = sender_acct.map_or(0, |a| a.balance);
        if tx.payload.nonce != sender_nonce {
            return Err(ExecutionError::InvalidNonce {
                expected: sender_nonce,
                actual: tx.payload.nonce,
            });
        }

        let total_debit = tx
            .payload
            .amount
            .checked_add(tx.payload.fee_unit)
            .ok_or(ExecutionError::ArithmeticOverflow)?;

        if sender_balance < total_debit {
            return Err(ExecutionError::InsufficientBalance);
        }

        let next_nonce = sender_nonce
            .checked_add(1)
            .ok_or(ExecutionError::ArithmeticOverflow)?;

        // Pre-check recipient addition before mutating sender so failed tx leaves state untouched
        let recipient_after = if tx.payload.sender == tx.payload.recipient {
            (sender_balance - total_debit)
                .checked_add(tx.payload.amount)
                .ok_or(ExecutionError::ArithmeticOverflow)?
        } else {
            let recipient_current = self
                .accounts
                .get(&tx.payload.recipient)
                .map_or(0, |a| a.balance);
            recipient_current
                .checked_add(tx.payload.amount)
                .ok_or(ExecutionError::ArithmeticOverflow)?
        };

        // Commit sender debit and nonce increment
        let sender_mut = self.accounts.entry(tx.payload.sender).or_default();
        sender_mut.balance = sender_balance - total_debit;
        sender_mut.nonce = next_nonce;

        // Commit recipient credit
        let recipient_mut = self.accounts.entry(tx.payload.recipient).or_default();
        recipient_mut.balance = recipient_after;

        Ok(())
    }

    /// Executes an ordered list of transactions deterministically.
    /// Individual invalid transactions are rejected cleanly without mutating state.
    pub fn apply_block_transactions(&mut self, txs: &[SignedTransaction]) -> BlockExecutionSummary {
        let mut receipts = Vec::with_capacity(txs.len());
        let mut applied_count = 0usize;
        let mut rejected_count = 0usize;

        for tx in txs {
            let tx_hash = tx.tx_hash().unwrap_or(Hash256::ZERO);
            match self.apply_transaction(tx) {
                Ok(()) => {
                    applied_count += 1;
                    receipts.push(ExecutionReceipt {
                        tx_hash,
                        success: true,
                        error: None,
                    });
                }
                Err(err) => {
                    rejected_count += 1;
                    receipts.push(ExecutionReceipt {
                        tx_hash,
                        success: false,
                        error: Some(err.to_string()),
                    });
                }
            }
        }

        BlockExecutionSummary {
            receipts,
            applied_count,
            rejected_count,
            state_root: self.state_root(),
        }
    }

    /// Computes a deterministic commitment over the sorted account map.
    /// NOTE: Production state trie (SMT vs MPT vs Verkle) is evaluated under ADR-0005.
    pub fn state_root(&self) -> Hash256 {
        let mut buffer = Vec::new();
        for (addr, acct) in &self.accounts {
            buffer.extend_from_slice(addr.as_bytes());
            buffer.extend_from_slice(&acct.balance.to_le_bytes());
            buffer.extend_from_slice(&acct.nonce.to_le_bytes());
        }
        sha256_domain(b"KYRAX_STATE_ROOT_PROTO_V1", &buffer)
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ExecutionError {
    #[error("invalid transaction: {0}")]
    InvalidTransaction(String),
    #[error("transaction chain id does not match node chain id")]
    ChainIdMismatch,
    #[error("invalid nonce: expected {expected}, got {actual}")]
    InvalidNonce { expected: Nonce, actual: Nonce },
    #[error("insufficient balance")]
    InsufficientBalance,
    #[error("arithmetic overflow")]
    ArithmeticOverflow,
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyrax_core::TransactionPayload;
    use kyrax_cryptography::KeyPair;

    fn make_signed_tx(
        kp: &KeyPair,
        recipient: Address,
        amount: BaseUnit,
        fee_unit: BaseUnit,
        nonce: Nonce,
    ) -> SignedTransaction {
        let payload = TransactionPayload {
            chain_id: ChainId::new("kyrax-local-devnet-0").unwrap(),
            sender: kp.public_key().derive_address(),
            recipient,
            amount,
            fee_unit,
            nonce,
            memo: Vec::new(),
        };
        let digest = payload.signing_digest().unwrap();
        SignedTransaction {
            payload,
            sender_public_key: kp.public_key(),
            signature: kp.sign(digest.as_bytes()),
        }
    }

    #[test]
    fn deterministic_transfer_and_replay_rejection() {
        let alice = KeyPair::generate();
        let bob = KeyPair::generate();
        let alice_addr = alice.public_key().derive_address();
        let bob_addr = bob.public_key().derive_address();

        let mut state =
            DeterministicState::with_chain_id(ChainId::new("kyrax-local-devnet-0").unwrap());
        state.accounts.insert(
            alice_addr,
            AccountState {
                balance: 1000,
                nonce: 0,
            },
        );

        let tx = make_signed_tx(&alice, bob_addr, 250, 5, 0);
        assert!(state.apply_transaction(&tx).is_ok());

        // Replaying the same transaction MUST fail on nonce mismatch
        assert_eq!(
            state.apply_transaction(&tx).unwrap_err(),
            ExecutionError::InvalidNonce {
                expected: 1,
                actual: 0
            }
        );
        assert_eq!(state.accounts.get(&alice_addr).unwrap().balance, 745);
        assert_eq!(state.accounts.get(&bob_addr).unwrap().balance, 250);
    }

    #[test]
    fn self_transfer_charges_only_fee_and_increments_nonce() {
        let alice = KeyPair::generate();
        let addr = alice.public_key().derive_address();
        let mut state =
            DeterministicState::with_chain_id(ChainId::new("kyrax-local-devnet-0").unwrap());
        state.accounts.insert(
            addr,
            AccountState {
                balance: 500,
                nonce: 0,
            },
        );

        let tx = make_signed_tx(&alice, addr, 200, 7, 0);
        assert!(state.apply_transaction(&tx).is_ok());
        assert_eq!(state.accounts.get(&addr).unwrap().balance, 493);
        assert_eq!(state.accounts.get(&addr).unwrap().nonce, 1);
    }

    #[test]
    fn state_root_is_independent_of_insertion_order() {
        let a = KeyPair::generate().public_key().derive_address();
        let b = KeyPair::generate().public_key().derive_address();

        let mut s1 = DeterministicState::default();
        s1.accounts.insert(
            a,
            AccountState {
                balance: 100,
                nonce: 1,
            },
        );
        s1.accounts.insert(
            b,
            AccountState {
                balance: 200,
                nonce: 2,
            },
        );

        let mut s2 = DeterministicState::default();
        s2.accounts.insert(
            b,
            AccountState {
                balance: 200,
                nonce: 2,
            },
        );
        s2.accounts.insert(
            a,
            AccountState {
                balance: 100,
                nonce: 1,
            },
        );

        assert_eq!(s1.state_root(), s2.state_root());
    }

    #[test]
    fn block_batch_records_receipts_and_isolates_invalid_tx() {
        let alice = KeyPair::generate();
        let bob = KeyPair::generate();
        let alice_addr = alice.public_key().derive_address();
        let bob_addr = bob.public_key().derive_address();

        let mut state =
            DeterministicState::with_chain_id(ChainId::new("kyrax-local-devnet-0").unwrap());
        state.accounts.insert(
            alice_addr,
            AccountState {
                balance: 100,
                nonce: 0,
            },
        );

        let valid = make_signed_tx(&alice, bob_addr, 40, 2, 0);
        let too_expensive = make_signed_tx(&alice, bob_addr, 999, 1, 1);
        let summary = state.apply_block_transactions(&[valid, too_expensive]);

        assert_eq!(summary.applied_count, 1);
        assert_eq!(summary.rejected_count, 1);
        assert!(summary.receipts[0].success);
        assert!(!summary.receipts[1].success);
        assert_eq!(state.accounts.get(&alice_addr).unwrap().balance, 58);
    }

    #[test]
    fn rejected_tx_from_unknown_sender_does_not_mutate_state_or_root() {
        let stranger = KeyPair::generate();
        let recipient = KeyPair::generate().public_key().derive_address();
        let stranger_addr = stranger.public_key().derive_address();

        let mut state =
            DeterministicState::with_chain_id(ChainId::new("kyrax-local-devnet-0").unwrap());
        let initial_root = state.state_root();

        let bad_nonce = make_signed_tx(&stranger, recipient, 10, 1, 1);
        assert_eq!(
            state.apply_transaction(&bad_nonce).unwrap_err(),
            ExecutionError::InvalidNonce {
                expected: 0,
                actual: 1
            }
        );

        let no_funds = make_signed_tx(&stranger, recipient, 10, 1, 0);
        assert_eq!(
            state.apply_transaction(&no_funds).unwrap_err(),
            ExecutionError::InsufficientBalance
        );

        let overflow_fee = make_signed_tx(&stranger, recipient, u128::MAX, 1, 0);
        assert_eq!(
            state.apply_transaction(&overflow_fee).unwrap_err(),
            ExecutionError::ArithmeticOverflow
        );

        assert!(!state.accounts.contains_key(&stranger_addr));
        assert!(state.accounts.is_empty());
        assert_eq!(state.state_root(), initial_root);
    }

    #[test]
    fn nonce_overflow_rejects_without_mutating_sender() {
        let alice = KeyPair::generate();
        let bob = KeyPair::generate();
        let alice_addr = alice.public_key().derive_address();
        let bob_addr = bob.public_key().derive_address();
        let mut state =
            DeterministicState::with_chain_id(ChainId::new("kyrax-local-devnet-0").unwrap());
        state.accounts.insert(
            alice_addr,
            AccountState {
                balance: 100,
                nonce: Nonce::MAX,
            },
        );
        let before = state.clone();
        let tx = make_signed_tx(&alice, bob_addr, 10, 1, Nonce::MAX);
        assert_eq!(
            state.apply_transaction(&tx).unwrap_err(),
            ExecutionError::ArithmeticOverflow
        );
        assert_eq!(state.accounts, before.accounts);
        assert_eq!(state.state_root(), before.state_root());
    }

    #[test]
    fn recipient_balance_overflow_rejects_without_mutating_either_account() {
        let alice = KeyPair::generate();
        let bob = KeyPair::generate();
        let alice_addr = alice.public_key().derive_address();
        let bob_addr = bob.public_key().derive_address();
        let mut state =
            DeterministicState::with_chain_id(ChainId::new("kyrax-local-devnet-0").unwrap());
        state.accounts.insert(
            alice_addr,
            AccountState {
                balance: 100,
                nonce: 0,
            },
        );
        state.accounts.insert(
            bob_addr,
            AccountState {
                balance: BaseUnit::MAX,
                nonce: 7,
            },
        );
        let before = state.clone();
        let tx = make_signed_tx(&alice, bob_addr, 1, 1, 0);
        assert_eq!(
            state.apply_transaction(&tx).unwrap_err(),
            ExecutionError::ArithmeticOverflow
        );
        assert_eq!(state.accounts, before.accounts);
        assert_eq!(state.state_root(), before.state_root());
    }

}
