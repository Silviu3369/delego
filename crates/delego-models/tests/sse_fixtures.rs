//! Every recorded stream in `fixtures/providers` (M0 T0.10), split at every byte: the parser
//! gives the same events as for the whole stream, and every recording ends cleanly (M2 T2.3).

use delego_models::sse::{SseLimits, SseParser, parse_all};
use std::path::{Path, PathBuf};

fn recorded_streams() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/providers");
    let mut found = Vec::new();
    let mut pending = vec![root];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("fixtures").flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "sse") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

#[test]
fn every_recorded_stream_parses_the_same_whatever_the_split() {
    let streams = recorded_streams();
    assert!(!streams.is_empty(), "no recorded streams found");
    for path in streams {
        let bytes = std::fs::read(&path).expect("read");
        let (whole, end) = parse_all(&bytes, SseLimits::default())
            .unwrap_or_else(|error| panic!("{}: {error:?}", path.display()));
        assert!(!whole.is_empty(), "{}: no events", path.display());
        assert!(
            !end.cut_off,
            "{}: ends in the middle of an event",
            path.display()
        );
        for cut in 0..=bytes.len() {
            let mut parser = SseParser::new(SseLimits::default());
            let mut events = parser.feed(&bytes[..cut]).expect("first part");
            events.extend(parser.feed(&bytes[cut..]).expect("second part"));
            assert_eq!(events, whole, "{}: split at byte {cut}", path.display());
            assert!(!parser.finish().cut_off);
        }
    }
}

#[test]
fn a_recorded_stream_cut_short_is_reported_as_cut_off() {
    for path in recorded_streams() {
        let bytes = std::fs::read(&path).expect("read");
        // Drop the final blank line: the last event never completes.
        let trimmed = bytes.trim_ascii_end();
        let (_, end) = parse_all(trimmed, SseLimits::default()).expect("parse");
        assert!(end.cut_off, "{}", path.display());
    }
}
