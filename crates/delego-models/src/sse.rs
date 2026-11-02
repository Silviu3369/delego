//! Server-sent events (model-gateway.md §8; M2 T2.3): the one parser every streaming adapter
//! uses. It follows the WHATWG "event stream" rules (HTML §9.2.5–9.2.6), with three Delego
//! choices, because the input comes from the network:
//!
//! - Invalid UTF-8 is an error, not replaced: a model's JSON is never repaired silently.
//! - Each event and the whole stream have a size limit, checked as bytes arrive, so a
//!   never-ending line cannot fill memory.
//! - [`SseParser::finish`] says whether the stream stopped in the middle of an event. The
//!   specification discards such an event; the adapters report the stream as incomplete.
//!
//! Bytes may arrive split anywhere, even inside a UTF-8 character or between CR and LF: the
//! events are the same as for the whole stream.

/// One dispatched event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SseEvent {
    /// The `event` field, or `message` when there was none.
    pub event: String,
    pub data: String,
    /// The last event id seen so far in the stream (it carries over to later events).
    pub id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SseLimits {
    /// Bytes of one event: its fields, data and any line not finished yet.
    pub max_event_bytes: usize,
    pub max_stream_bytes: usize,
}

impl Default for SseLimits {
    fn default() -> Self {
        SseLimits {
            max_event_bytes: 4 * 1024 * 1024,
            max_stream_bytes: 64 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SseError {
    EventTooLarge,
    StreamTooLarge,
    InvalidUtf8,
}

/// How a stream ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SseEnd {
    /// The stream stopped after some fields of an event but before its blank line.
    pub cut_off: bool,
}

#[derive(Debug, Default)]
pub struct SseParser {
    limits: SseLimits,
    /// The line being read, without its end.
    line: Vec<u8>,
    /// The previous byte was a CR: a following LF belongs to the same line end.
    after_cr: bool,
    /// The first bytes have been checked for a byte order mark.
    started: bool,
    /// Bytes seen before the start check was possible (fewer than three).
    head: Vec<u8>,
    event: String,
    data: String,
    /// A `data` field was seen for this event (an empty data buffer is still "something").
    has_fields: bool,
    last_id: String,
    retry: Option<u64>,
    event_bytes: usize,
    stream_bytes: usize,
}

const BOM: &[u8] = &[0xef, 0xbb, 0xbf];

impl SseParser {
    pub fn new(limits: SseLimits) -> Self {
        SseParser {
            limits,
            ..SseParser::default()
        }
    }

    /// The last `retry` value, in milliseconds.
    pub fn retry(&self) -> Option<u64> {
        self.retry
    }

    /// Feeds bytes; returns the events they complete.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Vec<SseEvent>, SseError> {
        self.stream_bytes += bytes.len();
        if self.stream_bytes > self.limits.max_stream_bytes {
            return Err(SseError::StreamTooLarge);
        }
        let mut events = Vec::new();
        if self.started {
            self.consume(bytes, &mut events)?;
            return Ok(events);
        }
        // One leading byte order mark is skipped; it can arrive split across feeds.
        self.head.extend_from_slice(bytes);
        if self.head.len() < BOM.len() && BOM.starts_with(&self.head) {
            return Ok(events);
        }
        self.started = true;
        let head = std::mem::take(&mut self.head);
        let rest = head.strip_prefix(BOM).unwrap_or(&head);
        self.consume(rest, &mut events)?;
        Ok(events)
    }

    fn consume(&mut self, bytes: &[u8], events: &mut Vec<SseEvent>) -> Result<(), SseError> {
        for &byte in bytes {
            match byte {
                b'\n' if self.after_cr => self.after_cr = false,
                b'\n' | b'\r' => {
                    self.after_cr = byte == b'\r';
                    let line = std::mem::take(&mut self.line);
                    if let Some(event) = self.line_done(&line)? {
                        events.push(event);
                    }
                }
                _ => {
                    self.after_cr = false;
                    self.line.push(byte);
                    self.event_bytes += 1;
                    if self.event_bytes > self.limits.max_event_bytes {
                        return Err(SseError::EventTooLarge);
                    }
                }
            }
        }
        Ok(())
    }

    fn line_done(&mut self, line: &[u8]) -> Result<Option<SseEvent>, SseError> {
        if line.is_empty() {
            return Ok(self.dispatch());
        }
        if line[0] == b':' {
            return Ok(None);
        }
        let text = std::str::from_utf8(line).map_err(|_| SseError::InvalidUtf8)?;
        let (name, value) = match text.split_once(':') {
            Some((name, value)) => (name, value.strip_prefix(' ').unwrap_or(value)),
            None => (text, ""),
        };
        match name {
            "event" => {
                self.event = value.to_string();
                self.has_fields = true;
            }
            "data" => {
                self.data.push_str(value);
                self.data.push('\n');
                self.has_fields = true;
            }
            "id" => {
                if !value.contains('\0') {
                    self.last_id = value.to_string();
                }
                self.has_fields = true;
            }
            "retry" => {
                if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
                    self.retry = value.parse().ok();
                }
                self.has_fields = true;
            }
            _ => self.has_fields = true,
        }
        Ok(None)
    }

    fn dispatch(&mut self) -> Option<SseEvent> {
        self.event_bytes = 0;
        self.has_fields = false;
        let event = std::mem::take(&mut self.event);
        let mut data = std::mem::take(&mut self.data);
        if data.is_empty() {
            return None;
        }
        data.pop(); // the LF after the last data line
        Some(SseEvent {
            event: if event.is_empty() {
                "message".to_string()
            } else {
                event
            },
            data,
            id: self.last_id.clone(),
        })
    }

    /// Ends the stream. An event not closed by a blank line is not dispatched; `cut_off` says
    /// whether there was one.
    pub fn finish(mut self) -> SseEnd {
        if !self.started && !self.head.is_empty() {
            // Fewer than three bytes, all of them a possible start of a byte order mark.
            let head = std::mem::take(&mut self.head);
            let mut ignored = Vec::new();
            self.started = true;
            let _ = self.consume(&head, &mut ignored);
        }
        SseEnd {
            cut_off: self.has_fields || !self.line.is_empty(),
        }
    }
}

/// Parses a whole stream at once (tests and recorded fixtures).
pub fn parse_all(bytes: &[u8], limits: SseLimits) -> Result<(Vec<SseEvent>, SseEnd), SseError> {
    let mut parser = SseParser::new(limits);
    let events = parser.feed(bytes)?;
    Ok((events, parser.finish()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(text: &str) -> Vec<(String, String, String)> {
        parse_all(text.as_bytes(), SseLimits::default())
            .expect("parse")
            .0
            .into_iter()
            .map(|e| (e.event, e.data, e.id))
            .collect()
    }

    fn data(text: &str) -> Vec<String> {
        events(text).into_iter().map(|(_, data, _)| data).collect()
    }

    fn split_everywhere_gives_the_same(text: &[u8]) {
        let whole = parse_all(text, SseLimits::default());
        for cut in 0..=text.len() {
            let mut parser = SseParser::new(SseLimits::default());
            let mut got = Vec::new();
            let result = parser
                .feed(&text[..cut])
                .and_then(|mut first| {
                    got.append(&mut first);
                    parser.feed(&text[cut..])
                })
                .map(|mut second| {
                    got.append(&mut second);
                    (got, parser.finish())
                });
            assert_eq!(result, whole, "split at byte {cut}");
        }
        let mut parser = SseParser::new(SseLimits::default());
        let mut got = Vec::new();
        for byte in text {
            got.extend(parser.feed(std::slice::from_ref(byte)).expect("byte"));
        }
        assert_eq!(Ok((got, parser.finish())), whole, "one byte at a time");
    }

    // The examples of HTML §9.2.6.

    #[test]
    fn spec_example_multi_line_data() {
        assert_eq!(data("data: YHOO\ndata: +2\ndata: 10\n\n"), ["YHOO\n+2\n10"]);
    }

    #[test]
    fn spec_example_test_stream_with_ids() {
        let stream = ": test stream\n\ndata: first event\nid: 1\n\ndata:second event\nid\n\ndata:  third event\n";
        assert_eq!(
            events(stream),
            [
                (
                    "message".to_string(),
                    "first event".to_string(),
                    "1".to_string()
                ),
                (
                    "message".to_string(),
                    "second event".to_string(),
                    String::new()
                ),
            ],
            "the third block has no blank line after it, so it is not dispatched"
        );
        let (_, end) = parse_all(stream.as_bytes(), SseLimits::default()).expect("parse");
        assert!(end.cut_off);
        assert_eq!(
            data(&format!("{stream}\n"))[2],
            " third event",
            "one leading space removed"
        );
    }

    #[test]
    fn spec_example_empty_data_and_a_lone_newline() {
        assert_eq!(data("data\n\ndata\ndata\n\ndata:"), ["", "\n"]);
    }

    #[test]
    fn spec_example_the_space_after_the_colon_is_optional() {
        assert_eq!(data("data:test\n\ndata: test\n\n"), ["test", "test"]);
    }

    // The rest of the rules.

    #[test]
    fn every_line_end_works_and_crlf_is_one_end() {
        for stream in [
            "data: a\n\n",
            "data: a\r\n\r\n",
            "data: a\r\r",
            "data: a\r\n\n",
            "data: a\n\r\n",
        ] {
            assert_eq!(data(stream), ["a"], "{stream:?}");
        }
        assert_eq!(data("data: a\r\ndata: b\r\n\r\n"), ["a\nb"]);
    }

    #[test]
    fn event_types_ids_comments_and_unknown_fields() {
        let stream =
            "event: delta\ndata: x\n\n:keep-alive\n\nfoo: bar\nEvent: ignored\ndata: y\n\n";
        assert_eq!(
            events(stream),
            [
                ("delta".to_string(), "x".to_string(), String::new()),
                ("message".to_string(), "y".to_string(), String::new()),
            ],
            "field names are case-sensitive; the type does not carry over"
        );
        assert_eq!(
            events("id: 7\ndata: a\n\ndata: b\n\n")[1].2,
            "7",
            "the id carries over"
        );
        assert_eq!(
            events("id: 7\n\nid: a\0b\ndata: c\n\n")[0].2,
            "7",
            "an id with NULL is ignored"
        );
        assert_eq!(
            data("event: ping\n\ndata: z\n\n"),
            ["z"],
            "no data, no event"
        );
        assert_eq!(
            data("data:x:y\n\n"),
            ["x:y"],
            "only the first colon separates"
        );
    }

    #[test]
    fn retry_takes_only_digits() {
        let mut parser = SseParser::new(SseLimits::default());
        parser
            .feed(b"retry: 1500\n\nretry: 15x\n\nretry:\n\n")
            .expect("feed");
        assert_eq!(parser.retry(), Some(1500));
    }

    #[test]
    fn one_leading_byte_order_mark_is_skipped() {
        assert_eq!(data("\u{feff}data: a\n\n"), ["a"]);
        assert_eq!(
            data("\u{feff}\u{feff}data: a\n\n"),
            Vec::<String>::new(),
            "a second one is part of the field name"
        );
        split_everywhere_gives_the_same("\u{feff}data: a\n\n".as_bytes());
        assert!(
            parse_all(&[0xef, 0xbb], SseLimits::default())
                .expect("parse")
                .1
                .cut_off
        );
    }

    #[test]
    fn invalid_utf8_is_an_error() {
        assert_eq!(
            parse_all(b"data: \xff\n\n", SseLimits::default()),
            Err(SseError::InvalidUtf8)
        );
    }

    #[test]
    fn utf8_split_inside_a_character_is_fine() {
        split_everywhere_gives_the_same("data: țăî 🔑\n\n".as_bytes());
    }

    #[test]
    fn limits_hold_as_bytes_arrive() {
        let limits = SseLimits {
            max_event_bytes: 16,
            max_stream_bytes: 64,
        };
        let mut parser = SseParser::new(limits);
        assert_eq!(
            parser.feed(b"data: 0123456789abcdef"),
            Err(SseError::EventTooLarge)
        );
        let mut parser = SseParser::new(limits);
        assert_eq!(
            parser.feed(b"data: 0123\n\n").map(|e| e.len()),
            Ok(1),
            "the count restarts per event"
        );
        assert_eq!(parser.feed(b"data: 0123\n\n").map(|e| e.len()), Ok(1));
        let mut parser = SseParser::new(limits);
        assert_eq!(parser.feed(&[b':'; 65]), Err(SseError::StreamTooLarge));
    }

    #[test]
    fn a_clean_end_is_not_cut_off() {
        assert!(
            !parse_all(b"data: a\n\n", SseLimits::default())
                .expect("parse")
                .1
                .cut_off
        );
        assert!(
            !parse_all(b"", SseLimits::default())
                .expect("parse")
                .1
                .cut_off
        );
        assert!(
            parse_all(b"data: a\n", SseLimits::default())
                .expect("parse")
                .1
                .cut_off
        );
        assert!(
            parse_all(b"data: a", SseLimits::default())
                .expect("parse")
                .1
                .cut_off
        );
    }

    #[test]
    fn splitting_never_changes_the_events() {
        split_everywhere_gives_the_same(
            b": c\r\nevent: e\r\ndata: one\r\ndata: two\r\nid: 9\r\n\r\ndata: x\r\rdata\n\n",
        );
    }
}
