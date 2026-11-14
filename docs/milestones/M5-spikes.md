# M5 spikes (14 Nov 2026)

Two spikes done before M5 starts, while M4's gate waited for Windows CI. They were done with scratch programs outside the repository; no product code changed. These notes feed M5's T5.0 (facts and decisions) and T5.2 (`ideas.md` I-11). Their facts go into `sources.md` and the ADRs when those tasks run, re-checked then.

## 1. rmcp over Delego's egress client (T5.0)

- Latest: `rmcp` 3.10.0, published 12 Nov 2026 (docs.rs). It links to the MCP specification `2026-07-28`. ADR-014 pins 1.x, so it needs an amendment.
- Module `rmcp::transport::streamable_http_client`, with the features `client` and `transport-streamable-http-client` (no `reqwest`). The trait `StreamableHttpClient` is the HTTP backend of `StreamableHttpClientTransport`:
  - supertraits: `Clone + Send + 'static`;
  - associated type: `type Error: Error + Send + Sync + 'static`;
  - required methods, each `async` (an `impl Future + Send`):
    - `post_message(uri, message: ClientJsonRpcMessage, session_id, auth_header: Option<String>, custom_headers: HashMap<HeaderName, HeaderValue>)`, which returns a `StreamableHttpPostResponse`;
    - `delete_session(uri, session_id, auth_header, custom_headers)`;
    - `get_stream(uri, session_id, last_event_id, auth_header, custom_headers)`, which returns a `BoxStream<'static, Result<Sse, SseError>>` (`Sse` from the `sse-stream` crate).
  - provided methods: `post_message_with_max_sse_event_size` and `get_stream_with_max_sse_event_size`. A custom client that parses SSE must override both to enforce the size limit.
  - limits: the built-in clients cap JSON bodies at 16 MiB and error bodies at 64 KiB; a custom client must enforce its own.
  - the trait is not dyn compatible; implementors are `reqwest::Client` (behind a feature), a Unix socket client and `AuthClient<C>`.
- A scratch crate with `rmcp = "=3.10.0"`, `default-features = false`, `features = ["client", "transport-streamable-http-client"]` resolves 65 crates. None of them is `reqwest`. New to Delego's lock file:
  - `rmcp` (Apache-2.0);
  - `futures` (MIT OR Apache-2.0);
  - `sse-stream` (MIT OR Apache-2.0);
  - `tokio-stream` (MIT).
  A few crates come in other versions, for example `syn` 3.0.10 and `const-oid` 0.10.3. All licences are on `deny.toml`'s allow-list.
- **So:** recommendation (a) of T5.0 is feasible. `delego-mcp` implements `StreamableHttpClient` over `delego-models`' egress client (which already parses SSE: the `sse_parser` fuzz target) and enforces Delego's own size and time limits. To do at T5.0:
  - pick a version at least two weeks old, per the update policy in `dependencies.md` (3.10.0 is two days old);
  - read the trait's source for the exact types;
  - check `cargo deny`.

## 2. Windows Credential Manager under concurrent changes (T5.2, I-11)

Method: a scratch program using `delego_win::credentials` (the product's own functions), 20 s per scenario. Each churn thread repeatedly:
1. writes one of four names of its own;
2. reads it back at once, then polls every 1 ms for up to 2 s until it is visible;
3. deletes it and polls until it is absent.

Eight further credentials per process are written once and never touched. After every thread and process stops and 3 s pass, the program counts:
- the written-once credentials that are missing (lost writes);
- the churn names whose last change was a successful delete but which are present (undone deletes).

| Scenario | Writes | Not visible at once | Never visible within 2 s | Slowest to become visible | Deletes | Never gone within 2 s | Deleted but present at the end | Written once and lost |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| A: 1 process, 1 writer | 1,330 | 0 | 0 | under 1 ms | 1,330 | 0 | 0 | 0 of 8 |
| B: 1 process, 8 writers | 73,667 | 13 | 4 | 63 ms | 73,658 | 2 | 2 of 32 | 0 of 8 |
| C: 4 processes × 4 writers (sums) | 165,752 | 2 | 1 | 67 ms | 165,750 | 1 | 1 of 64 | 0 of 32 |

Earlier the same day, three cruder runs gave the same picture:
- 23 deleted credentials were present afterwards;
- in one run of four processes, one process's written-once credentials read as missing for its whole 25 s.

Conclusions for T5.2:
- **With one writer, nothing is lost.** The anomalies need changes made at the same time, from threads or processes.
- **Under concurrency, roughly 1 change in 25,000 (B: 6 of 147,325) to 1 in 165,000 (C: 2 of 331,502) is lost or undone.** A successful `CredWriteW` whose credential never becomes visible, or a successful `CredDeleteW` whose credential stays. Others become visible late, up to about 70 ms.
- **A read-back with a bounded wait (about 200 ms), then one repeat of the change, then a final read-back** would catch every case seen. The product's call sites are rare (a person entering a key or token, removing an account), so the cost is negligible.
- Delego's own tests now avoid concurrent changes (`credential_lock`, T4.8). Other programs on the computer can still change credentials at the same moment, so the product needs the confirmation.

Every spike credential was deleted afterwards (`cmdkey /list` shows none). Silviu's three credentials (`delego/account/w2-test`, `delego/provider/deepseek`, `delego/provider/gemini`) were present before and after; their values were never read.
