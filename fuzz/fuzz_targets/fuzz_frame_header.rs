#![no_main]

use kyrax_network::decode_frame_header;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.len() >= 4 {
        let header = [data[0], data[1], data[2], data[3]];
        let _ = decode_frame_header(header, 2 * 1024 * 1024);
    }
});
