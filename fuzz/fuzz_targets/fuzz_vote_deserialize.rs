#![no_main]

use kyrax_consensus::SignedConsensusVote;
use kyrax_types::ChainId;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(vote) = bincode::deserialize::<SignedConsensusVote>(data) {
        if let Ok(chain_id) = ChainId::new("kyrax-local-devnet-0") {
            let _ = vote.verify(&chain_id);
        }
    }
});
