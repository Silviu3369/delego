# Dependencies

Every third-party dependency is listed here **before** it is added. Status values: `candidate` (not yet added; verify version, licence and API on docs.rs or the official site), `added` (in Cargo.lock / package-lock.json), `rejected` (with reason).

Licence allow-list (see `deny.toml`): MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Unicode-3.0, Zlib. Anything else needs a decision. Per-crate exceptions follow ADR-029 and are listed in the table below.

**No model vendor SDKs (ADR-027).** Delego reaches models only through its own protocol adapters. Known vendor SDK crates are banned in `deny.toml`; keep the list here, with the date it was checked on crates.io.

| Banned crate (vendor SDK) | Checked |
| --- | --- |
| *to be filled at T0.2 from crates.io; do not guess names* | — |

**Licence exceptions (ADR-029).**

| Crate | Licence | Pulled in by | Reason | Decided |
| --- | --- | --- | --- | --- |
| *to be filled at T0.2 from `cargo deny check`; expected candidates: `option-ext` (MPL-2.0, via `dirs`), `webpki-roots` (CDLA-Permissive-2.0, only if bundled roots are used)* | | | | |

| Crate / package | Purpose | Used in | Security relevance | Status |
| --- | --- | --- | --- | --- |
| tokio | Async runtime, Windows named pipes (`tokio::net::windows::named_pipe`) | engine, runtime | High (IPC) | candidate |
| serde, serde_json | Serialization | all | Medium (parsing untrusted input) | candidate |
| schemars | JSON Schema from Rust types | protocol, skills | Low | candidate |
| uuid (v7) | Ids | domain | Low | candidate |
| sha2 | SHA-256 digests | ledger, artifacts | High | candidate |
| RFC 8785 implementation | Canonical JSON for action digests | ledger | High | candidate (crate or in-house with test vectors) |
| rusqlite (bundled) | SQLite access | storage | High | candidate (confirm FTS5 enabled) |
| reqwest (rustls) | HTTP client; built with proxies disabled (`no_proxy`) and the shared address-checking resolver | models, tools | High (egress) | candidate |
| rustls-platform-verifier | TLS certificate verification through the Windows certificate store, instead of bundled roots | models, tools, mcp | High (TLS) | candidate (ADR-029) |
| rmcp | Official MCP Rust SDK | mcp (M5) | High | candidate (pin exact 1.x) |
| windows / windows-sys | Win32 APIs: pipe security, process identity, DPAPI | delego-win | Critical (`unsafe`) | candidate |
| keyring (+ Windows backend) | Credential Manager access | secrets | Critical | candidate (ADR-021 spike) |
| tracing, tracing-subscriber | Structured logging | all | Medium (redaction) | candidate |
| clap | Argument parsing for `delego-engine` | engine | Low | candidate |
| thiserror | Error types | all | Low | candidate |
| proptest | Property tests | dev | Low | candidate |
| cargo-fuzz (tool) | Fuzzing | dev | Low | candidate |
| cargo-deny, cargo-audit (tools) | Supply-chain checks | CI | High | candidate |
| tauri 2.x (+ tauri-build) | Desktop shell; no updater plugin (ADR-030) | desktop | High | candidate (pin exact stable 2.x) |
| @tauri-apps/api 2.x | Frontend bridge | desktop | Medium | candidate |
| react, react-dom, typescript | UI | desktop | Medium | candidate |

Update policy (default): patch updates monthly after `cargo audit`/`npm audit`; minor updates per milestone with tests; major updates only with a reason in the PR. Security advisories: immediately.
