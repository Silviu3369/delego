//! Fuzz target for the IPC frame decoder: any bytes may come down the pipe, and the decoder must
//! return an error rather than panic, allocate past the limit or loop.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = delego_protocol::decode_frame(data);
    let _ = delego_protocol::read_frame(&mut std::io::Cursor::new(data));
});
