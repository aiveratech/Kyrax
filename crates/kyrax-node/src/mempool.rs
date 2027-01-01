//! # kyrax-node::mempool
//!
//! Bounded, deterministic transaction pool for KYX-001B.
//! Enforces chain isolation, size caps, strict Ed25519 signature verification,
//! hash and `(sender, nonce)` deduplication, and arrival-order-independent selection.

use kyrax_core::{CoreError, SignedTransaction, MAX_BLOCK_TXS, MAX_TX_MEMO_BYTES};
use kyrax_types::{Address, ChainId, Hash256, Nonce};
use std::collections::{BTreeMap, HashMap};
use thiserror::Error;

/// Default maximum serialized byte size for a single transaction.
pub const DEFAULT_MAX_TX_BYTES: usize = 16 * 1024;
/// Default maximum number of pending transactions held in the pool.
pub const DEFAULT_MAX_POOL_TXS: usize = 4_096;
/// Default maximum pending transactions allowed per sender address.
pub const DEFAULT_MAX_TXS_PER_SENDER: usize = 64;
/// Default maximum total serialized bytes held in the pool.
pub const DEFAULT_MAX_POOL_BYTES: usize = 8 * 1024 * 1024;

/// Configuration bounds for [`TransactionPool`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MempoolConfig {
    pub chain_id: ChainId,
    pub max_tx_bytes: usize,
    pub max_txs: usize,
    pub max_txs_per_sender: usize,
    pub max_total_bytes: usize,
}

impl MempoolConfig {
    pub fn new(chain_id: ChainId) -> Self {
        Self {
            chain_id,
            max_tx_bytes: DEFAULT_MAX_TX_BYTES,
            max_txs: DEFAULT_MAX_POOL_TXS,
            max_txs_per_sender: DEFAULT_MAX_TXS_PER_SENDER,
            max_total_bytes: DEFAULT_MAX_POOL_BYTES,
        }
    }
}

/// Reason a candidate transaction was rejected from the pool.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum MempoolError {
    #[error("chain id mismatch: expected '{expected}', got '{actual}'")]
    ChainIdMismatch { expected: String, actual: String },
    #[error("transaction memo exceeds maximum allowed size ({MAX_TX_MEMO_BYTES} bytes)")]
    MemoTooLarge,
    #[error("transaction serialized size {actual} exceeds limit {limit}")]
    TxTooLarge { actual: u64, limit: usize },
    #[error("invalid transaction signature or sender derivation: {0}")]
    InvalidTransaction(CoreError),
    #[error("duplicate transaction hash: {0}")]
    DuplicateHash(Hash256),
    #[error("duplicate sender nonce ({sender}, {nonce})")]
    DuplicateNonce { sender: Address, nonce: Nonce },
    #[error("mempool transaction count limit reached ({limit})")]
    PoolFull { limit: usize },
    #[error("mempool total byte limit reached ({limit})")]
    PoolBytesFull { limit: usize },
    #[error("sender pending transaction limit reached ({limit})")]
    SenderLimitReached { limit: usize },
    #[error("serialization error: {0}")]
    Serialization(String),
}

struct PoolEntry {
    tx: SignedTransaction,
    encoded_bytes: usize,
}

/// Deterministic ordering key independent of wall-clock arrival time.
/// Sorted by: fee_unit DESC, nonce ASC, tx_hash ASC.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct SelectionKey {
    inverse_fee: u128,
    nonce: Nonce,
    tx_hash: Hash256,
}

/// Bounded in-memory pool of validated pending transactions.
pub struct TransactionPool {
    config: MempoolConfig,
    entries: HashMap<Hash256, PoolEntry>,
    by_sender_nonce: BTreeMap<(Address, Nonce), Hash256>,
    sender_counts: HashMap<Address, usize>,
    total_bytes: usize,
}

impl TransactionPool {
    pub fn new(config: MempoolConfig) -> Self {
        Self {
            config,
            entries: HashMap::new(),
            by_sender_nonce: BTreeMap::new(),
            sender_counts: HashMap::new(),
            total_bytes: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn contains(&self, tx_hash: &Hash256) -> bool {
        self.entries.contains_key(tx_hash)
    }

    pub fn get(&self, tx_hash: &Hash256) -> Option<&SignedTransaction> {
        self.entries.get(tx_hash).map(|entry| &entry.tx)
    }

    /// Validates and inserts a signed transaction into the pool.
    pub fn insert(&mut self, tx: SignedTransaction) -> Result<Hash256, MempoolError> {
        if tx.payload.chain_id != self.config.chain_id {
            return Err(MempoolError::ChainIdMismatch {
                expected: self.config.chain_id.as_str().to_string(),
                actual: tx.payload.chain_id.as_str().to_string(),
            });
        }
        if tx.payload.memo.len() > MAX_TX_MEMO_BYTES {
            return Err(MempoolError::MemoTooLarge);
        }

        let serialized_len = bincode::serialized_size(&tx)
            .map_err(|e| MempoolError::Serialization(e.to_string()))?;
        if serialized_len > self.config.max_tx_bytes as u64 {
            return Err(MempoolError::TxTooLarge {
                actual: serialized_len,
                limit: self.config.max_tx_bytes,
            });
        }
        let encoded_bytes = usize::try_from(serialized_len)
            .map_err(|e| MempoolError::Serialization(e.to_string()))?;

        let tx_hash = tx.tx_hash().map_err(MempoolError::InvalidTransaction)?;
        if self.entries.contains_key(&tx_hash) {
            return Err(MempoolError::DuplicateHash(tx_hash));
        }

        let sender_nonce = (tx.payload.sender, tx.payload.nonce);
        if self.by_sender_nonce.contains_key(&sender_nonce) {
            return Err(MempoolError::DuplicateNonce {
                sender: tx.payload.sender,
                nonce: tx.payload.nonce,
            });
        }

        if self.entries.len() >= self.config.max_txs {
            return Err(MempoolError::PoolFull {
                limit: self.config.max_txs,
            });
        }
        if self.total_bytes.saturating_add(encoded_bytes) > self.config.max_total_bytes {
            return Err(MempoolError::PoolBytesFull {
                limit: self.config.max_total_bytes,
            });
        }
        let sender_count = self
            .sender_counts
            .get(&tx.payload.sender)
            .copied()
            .unwrap_or(0);
        if sender_count >= self.config.max_txs_per_sender {
            return Err(MempoolError::SenderLimitReached {
                limit: self.config.max_txs_per_sender,
            });
        }

        tx.verify_signature_and_sender()
            .map_err(MempoolError::InvalidTransaction)?;

        self.entries
            .insert(tx_hash, PoolEntry { tx, encoded_bytes });
        self.by_sender_nonce.insert(sender_nonce, tx_hash);
        self.sender_counts.insert(sender_nonce.0, sender_count + 1);
        self.total_bytes = self.total_bytes.saturating_add(encoded_bytes);
        Ok(tx_hash)
    }

    /// Returns up to `max_count.min(MAX_BLOCK_TXS)` transactions in deterministic order
    /// without removing them from the pool.
    pub fn select_for_block(&self, max_count: usize) -> Vec<SignedTransaction> {
        let cap = max_count.min(MAX_BLOCK_TXS);
        let mut ordered: Vec<(SelectionKey, &SignedTransaction)> = self
            .entries
            .iter()
            .map(|(hash, entry)| {
                let key = SelectionKey {
                    inverse_fee: u128::MAX - entry.tx.payload.fee_unit,
                    nonce: entry.tx.payload.nonce,
                    tx_hash: *hash,
                };
                (key, &entry.tx)
            })
            .collect();
        ordered.sort_by_key(|(key, _)| *key);
        ordered
            .into_iter()
            .take(cap)
            .map(|(_, tx)| tx.clone())
            .collect()
    }

    /// Removes transactions whose canonical hashes were committed in a finalized block.
    pub fn remove_committed(&mut self, committed_hashes: &[Hash256]) -> usize {
        let mut removed = 0;
        for hash in committed_hashes {
            if self.remove_one(hash) {
                removed += 1;
            }
        }
        removed
    }

    /// Removes any pending transactions for `sender` with `nonce < next_nonce`.
    pub fn prune_below_nonce(&mut self, sender: Address, next_nonce: Nonce) -> usize {
        let to_remove: Vec<Hash256> = self
            .by_sender_nonce
            .range((sender, 0)..(sender, next_nonce))
            .map(|(_, hash)| *hash)
            .collect();
        self.remove_committed(&to_remove)
    }

    fn remove_one(&mut self, tx_hash: &Hash256) -> bool {
        let Some(entry) = self.entries.remove(tx_hash) else {
            return false;
        };
        let sender = entry.tx.payload.sender;
        let nonce = entry.tx.payload.nonce;
        self.by_sender_nonce.remove(&(sender, nonce));
        if let Some(count) = self.sender_counts.get_mut(&sender) {
            if *count <= 1 {
                self.sender_counts.remove(&sender);
            } else {
                *count -= 1;
            }
        }
        self.total_bytes = self.total_bytes.saturating_sub(entry.encoded_bytes);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyrax_core::TransactionPayload;
    use kyrax_cryptography::KeyPair;
    use kyrax_types::BaseUnit;

    fn test_chain_id() -> ChainId {
        ChainId::new("kyrax-local-devnet-0").unwrap()
    }

    fn make_signed_tx(
        sender: &KeyPair,
        recipient: Address,
        chain_id: ChainId,
        amount: BaseUnit,
        fee_unit: BaseUnit,
        nonce: Nonce,
        memo: Vec<u8>,
    ) -> SignedTransaction {
        let payload = TransactionPayload {
            chain_id,
            sender: sender.public_key().derive_address(),
            recipient,
            amount,
            fee_unit,
            nonce,
            memo,
        };
        let digest = payload.signing_digest().unwrap();
        SignedTransaction {
            payload,
            sender_public_key: sender.public_key(),
            signature: sender.sign(digest.as_bytes()),
        }
    }

    #[test]
    fn admits_valid_transaction() {
        let mut pool = TransactionPool::new(MempoolConfig::new(test_chain_id()));
        let sender = KeyPair::generate();
        let recipient = KeyPair::generate().public_key().derive_address();
        let tx = make_signed_tx(&sender, recipient, test_chain_id(), 100, 5, 0, vec![]);
        let hash = pool.insert(tx).unwrap();
        assert_eq!(pool.len(), 1);
        assert!(pool.contains(&hash));
        assert!(pool.total_bytes() > 0);
    }

    #[test]
    fn rejects_wrong_chain_id() {
        let mut pool = TransactionPool::new(MempoolConfig::new(test_chain_id()));
        let sender = KeyPair::generate();
        let recipient = KeyPair::generate().public_key().derive_address();
        let wrong = ChainId::new("other-chain").unwrap();
        let tx = make_signed_tx(&sender, recipient, wrong, 10, 1, 0, vec![]);
        assert!(matches!(
            pool.insert(tx),
            Err(MempoolError::ChainIdMismatch { .. })
        ));
    }

    #[test]
    fn rejects_duplicate_hash_and_duplicate_nonce() {
        let mut pool = TransactionPool::new(MempoolConfig::new(test_chain_id()));
        let sender = KeyPair::generate();
        let recipient = KeyPair::generate().public_key().derive_address();
        let tx1 = make_signed_tx(&sender, recipient, test_chain_id(), 10, 1, 0, vec![]);
        let tx1_dup = tx1.clone();
        let tx_same_nonce = make_signed_tx(&sender, recipient, test_chain_id(), 20, 9, 0, vec![]);

        let h1 = pool.insert(tx1).unwrap();
        assert_eq!(pool.insert(tx1_dup), Err(MempoolError::DuplicateHash(h1)));
        assert_eq!(
            pool.insert(tx_same_nonce),
            Err(MempoolError::DuplicateNonce {
                sender: sender.public_key().derive_address(),
                nonce: 0,
            })
        );
    }

    #[test]
    fn rejects_invalid_signature() {
        let mut pool = TransactionPool::new(MempoolConfig::new(test_chain_id()));
        let sender = KeyPair::generate();
        let recipient = KeyPair::generate().public_key().derive_address();
        let mut tx = make_signed_tx(&sender, recipient, test_chain_id(), 10, 1, 0, vec![]);
        tx.payload.amount = 999;
        assert!(matches!(
            pool.insert(tx),
            Err(MempoolError::InvalidTransaction(
                CoreError::InvalidSignature
            ))
        ));
    }

    #[test]
    fn rejects_oversized_memo_and_tx_bytes() {
        let mut config = MempoolConfig::new(test_chain_id());
        config.max_tx_bytes = 180;
        let mut pool = TransactionPool::new(config);
        let sender = KeyPair::generate();
        let recipient = KeyPair::generate().public_key().derive_address();

        let big_memo = make_signed_tx(
            &sender,
            recipient,
            test_chain_id(),
            1,
            1,
            0,
            vec![1u8; MAX_TX_MEMO_BYTES + 1],
        );
        assert_eq!(pool.insert(big_memo), Err(MempoolError::MemoTooLarge));

        let big_tx = make_signed_tx(&sender, recipient, test_chain_id(), 1, 1, 1, vec![2u8; 300]);
        assert!(matches!(
            pool.insert(big_tx),
            Err(MempoolError::TxTooLarge { .. })
        ));
    }

    #[test]
    fn enforces_pool_and_sender_limits() {
        let mut config = MempoolConfig::new(test_chain_id());
        config.max_txs = 2;
        config.max_txs_per_sender = 1;
        let mut pool = TransactionPool::new(config);

        let s1 = KeyPair::generate();
        let s2 = KeyPair::generate();
        let s3 = KeyPair::generate();
        let recipient = KeyPair::generate().public_key().derive_address();

        pool.insert(make_signed_tx(
            &s1,
            recipient,
            test_chain_id(),
            1,
            1,
            0,
            vec![],
        ))
        .unwrap();
        assert_eq!(
            pool.insert(make_signed_tx(
                &s1,
                recipient,
                test_chain_id(),
                1,
                2,
                1,
                vec![]
            )),
            Err(MempoolError::SenderLimitReached { limit: 1 })
        );
        pool.insert(make_signed_tx(
            &s2,
            recipient,
            test_chain_id(),
            1,
            1,
            0,
            vec![],
        ))
        .unwrap();
        assert_eq!(
            pool.insert(make_signed_tx(
                &s3,
                recipient,
                test_chain_id(),
                1,
                1,
                0,
                vec![]
            )),
            Err(MempoolError::PoolFull { limit: 2 })
        );
    }

    #[test]
    fn selection_order_is_deterministic_independent_of_arrival() {
        let s1 = KeyPair::generate();
        let recipient = KeyPair::generate().public_key().derive_address();
        let tx_low = make_signed_tx(&s1, recipient, test_chain_id(), 10, 1, 0, vec![]);
        let tx_high_n2 = make_signed_tx(&s1, recipient, test_chain_id(), 10, 50, 2, vec![]);
        let tx_high_n1 = make_signed_tx(&s1, recipient, test_chain_id(), 10, 50, 1, vec![]);

        let mut pool_a = TransactionPool::new(MempoolConfig::new(test_chain_id()));
        pool_a.insert(tx_low.clone()).unwrap();
        pool_a.insert(tx_high_n2.clone()).unwrap();
        pool_a.insert(tx_high_n1.clone()).unwrap();

        let mut pool_b = TransactionPool::new(MempoolConfig::new(test_chain_id()));
        pool_b.insert(tx_high_n1).unwrap();
        pool_b.insert(tx_low).unwrap();
        pool_b.insert(tx_high_n2).unwrap();

        let order_a: Vec<Hash256> = pool_a
            .select_for_block(10)
            .into_iter()
            .map(|tx| tx.tx_hash().unwrap())
            .collect();
        let order_b: Vec<Hash256> = pool_b
            .select_for_block(10)
            .into_iter()
            .map(|tx| tx.tx_hash().unwrap())
            .collect();
        assert_eq!(order_a, order_b);

        let fees: Vec<u128> = pool_a
            .select_for_block(10)
            .into_iter()
            .map(|tx| tx.payload.fee_unit)
            .collect();
        assert_eq!(fees, vec![50, 50, 1]);
    }

    #[test]
    fn removes_committed_and_prunes_stale_nonces() {
        let mut pool = TransactionPool::new(MempoolConfig::new(test_chain_id()));
        let sender = KeyPair::generate();
        let addr = sender.public_key().derive_address();
        let recipient = KeyPair::generate().public_key().derive_address();

        let h0 = pool
            .insert(make_signed_tx(
                &sender,
                recipient,
                test_chain_id(),
                1,
                1,
                0,
                vec![],
            ))
            .unwrap();
        pool.insert(make_signed_tx(
            &sender,
            recipient,
            test_chain_id(),
            1,
            1,
            1,
            vec![],
        ))
        .unwrap();
        pool.insert(make_signed_tx(
            &sender,
            recipient,
            test_chain_id(),
            1,
            1,
            2,
            vec![],
        ))
        .unwrap();

        assert_eq!(pool.remove_committed(&[h0]), 1);
        assert_eq!(pool.len(), 2);
        assert_eq!(pool.prune_below_nonce(addr, 2), 1);
        assert_eq!(pool.len(), 1);
        assert_eq!(pool.select_for_block(1)[0].payload.nonce, 2);
    }
}
