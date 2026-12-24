#![no_main]

use kyrax_consensus::{QuorumCertificate, QuorumModel};
use kyrax_types::ChainId;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(qc) = bincode::deserialize::<QuorumCertificate>(data) {
        if let (Ok(chain_id), Ok(model)) = (
            ChainId::new("kyrax-local-devnet-0"),
            QuorumModel::new(Vec::new()),
        ) {
            let _ = qc.verify(&chain_id, &model);
        }
    }
});
