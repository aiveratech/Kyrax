#![no_main]

use kyrax_cryptography::DigitalSignature;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = bincode::deserialize::<DigitalSignature>(data);
});
