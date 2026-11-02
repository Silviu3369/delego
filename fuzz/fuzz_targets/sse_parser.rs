//! The SSE parser (M2 T2.3) on arbitrary bytes, split at a point chosen by the first byte:
//! it never panics, and a split stream gives exactly the events of the whole stream (or an
//! error when the whole stream is an error).
#![no_main]

use delego_models::sse::{SseLimits, SseParser, parse_all};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&first, stream)) = data.split_first() else {
        return;
    };
    let limits = SseLimits {
        max_event_bytes: 4096,
        max_stream_bytes: 1 << 20,
    };
    let whole = parse_all(stream, limits);
    let cut = usize::from(first) % (stream.len() + 1);
    let mut parser = SseParser::new(limits);
    let split = match parser.feed(&stream[..cut]) {
        Err(error) => Err(error),
        Ok(mut events) => match parser.feed(&stream[cut..]) {
            Err(error) => Err(error),
            Ok(more) => {
                events.extend(more);
                Ok((events, parser.finish()))
            }
        },
    };
    match whole {
        Ok(expected) => assert_eq!(split, Ok(expected)),
        // Which limit trips first can depend on the split; that an error happens cannot.
        Err(_) => assert!(split.is_err()),
    }
});
