#![no_main]


use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = wavicle::decode_stream(data);
    let _ = wavicle::StreamInfo::scan(data);
});
