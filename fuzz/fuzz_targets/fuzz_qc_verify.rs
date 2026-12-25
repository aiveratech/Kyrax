#![no_main]

use kyrax_consensus::{QuorumCertificate, QuorumModel, ValidatorInfo};
use kyrax_cryptography::KeyPair;
use kyrax_types::ChainId;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(qc) = bincode::deserialize::<QuorumCertificate>(data) {
        let validators = (1u8..=4u8)
            .map(|id| {
                let kp = KeyPair::from_seed_bytes([id; 32]);
                ValidatorInfo {
                    address: kp.public_key().derive_address(),
                    voting_power: 1,
                    active: true,
                }
            })
            .collect();
        if let (Ok(chain_id), Ok(model)) = (
            ChainId::new("kyrax-local-devnet-0"),
            QuorumModel::new(validators),
        ) {
            let _ = qc.verify(&chain_id, &model);
        }
    }
});
