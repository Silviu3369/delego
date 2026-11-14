# Dependencies

Every third-party dependency is listed here **before** it is added. Status values: `candidate` (not yet added; verify version, licence and API on docs.rs or the official site), `added` (in Cargo.lock / package-lock.json), `rejected` (with reason).

Licence allow-list (see `deny.toml`): MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Unicode-3.0, Zlib. Anything else needs a decision. Per-crate exceptions follow ADR-029 and are listed in the table below.

**No model vendor SDKs (ADR-027).** Delego reaches models only through its own protocol adapters. Known vendor SDK crates are banned in `deny.toml`; keep the list here, with the date it was checked on crates.io.

Every name below was confirmed to exist on crates.io on 1 Nov 2026 (search API and `/api/v1/crates/<name>`). Banned in all versions in `deny.toml` `[bans]`. The Q20 architecture test also rejects any crate whose name contains a vendor name, which catches SDKs not listed here.

| Banned crate | Kind | Checked |
| --- | --- | --- |
| `openai`, `openai-api-rs`, `async-openai`, `async-openai-macros` | OpenAI SDKs | 1 Nov 2026 |
| `openai-protocol`, `openai-harmony` | OpenAI wire types and formats | 1 Nov 2026 |
| `anthropic`, `anthropic-sdk`, `anthropic-rs`, `async-anthropic`, `misanthropy`, `clust` | Anthropic SDKs | 1 Nov 2026 |
| `ollama`, `ollama-rs`, `lm-studio-api`, `lm-studio-api-extended` | Local server SDKs | 1 Nov 2026 |
| `gemini-rs`, `mistralai-client`, `deepseek-api`, `qwen`, `github-copilot-sdk` | Other vendor SDKs | 1 Nov 2026 |
| `genai`, `llm`, `llm_adapter`, `liter-llm`, `edgequake-llm` | Third-party multi-provider model abstractions (ADR-015) | 1 Nov 2026 |
| `rig`, `rig-core`, `langchain-rust`, `swiftide`, `swiftide-core` | Agent frameworks (ADR-006) | 1 Nov 2026 |

**Licence exceptions (ADR-029).**

| Crate | Licence | Pulled in by | Reason | Decided |
| --- | --- | --- | --- | --- |
| `cssparser` 0.37.0 | MPL-2.0 | `dom_query` ← `tauri-utils` ← Tauri | Tauri cannot be used without it | accepted 1 Nov 2026 (ADR-029), pinned to this version |
| `cssparser-macros` 0.7.1 | MPL-2.0 | `cssparser` | same | accepted 1 Nov 2026, pinned |
| `dtoa-short` 0.3.5 | MPL-2.0 | `cssparser` | same | accepted 1 Nov 2026, pinned |
| `selectors` 0.38.0 | MPL-2.0 | `dom_query` ← `tauri-utils` | same | accepted 1 Nov 2026, pinned |
| `option-ext` 0.2.0 | MPL-2.0 | `dirs-sys` ← `dirs` ← Tauri | same | accepted 1 Nov 2026, pinned |
| `libfuzzer-sys` 0.4.13 | (MIT OR Apache-2.0) AND NCSA | `fuzz/` only (outside the product graph) | development tool, never shipped | accepted 1 Nov 2026 for `fuzz/` only |

| Crate / package | Purpose | Used in | Security relevance | Status |
| --- | --- | --- | --- | --- |
| tokio 1.54.1 (MIT), features `rt`, `macros`, `time`, `sync`; `net` in delego-win for the named pipe (T1.9; its TCP/UDP types stay banned by clippy); `net`, `io-util` in delego-client (T3.1) | Async runtime for the gateway, dispatcher and run engine | testkit (T1.6); tools: timeouts and retry delays (T1.7); runtime: the run loop is async (T1.8); models and engine as they gain async code; client: the pipe client and the shell's link (T3.1) | High (IPC) | added (T1.6) |
| serde_json 1.0.154 (MIT OR Apache-2.0), feature `float_roundtrip` | JSON parsing and serialization; first used to read `cargo metadata` in the architecture tests. `float_roundtrip` is required: without it floats parse best-effort and digests can differ (T0.5) | tests/architecture (T0.3); domain `canonical` (T0.5); protocol; models, tools, testkit (T1.6); ledger payloads (T1.7); skills: schemas and eval files of packages (T2.15); client and desktop: the shell's command surface (T3.2) | Medium (parses untrusted input) | added (T0.3) |
| serde 1.0.229 (MIT OR Apache-2.0), feature `derive` | Serialization derive for protocol messages; in tools, the visitor of the strict argument parser that rejects duplicate member names (T1.7) | protocol; tools; runtime: pinned configuration and acceptance (T1.8); client: the shell's rejections (T3.2); later all | Medium (parsing untrusted input) | added (T0.6) |
| schemars 1.2.3 (MIT), feature `uuid1` | JSON Schema from Rust types (`#[derive(JsonSchema)]`, `schema_for!`, checked on docs.rs) | protocol; later skills | Low | added (T0.6) |
| libfuzzer-sys 0.4.13 ((MIT OR Apache-2.0) AND NCSA) | cargo-fuzz targets for the frame decoder and the SSE parser (T2.3) | `fuzz/` only: a standalone crate outside the product workspace, never shipped and not seen by `cargo deny` | Low (development tool) | added (T0.6); **NCSA is outside the allow-list: accepted for `fuzz/` only (ADR-029)** |
| uuid 1.29.0 (Apache-2.0 OR MIT), features `v7`, `serde` (+ default `std`); `v4` in the engine (T1.9) | UUIDv7 ids behind `IdSource` (`Uuid::now_v7`, `Builder::from_unix_timestamp_millis`, checked on docs.rs). `v4`: the random part of the pipe name, two `Uuid::new_v4()` (244 random bits from the OS through `getrandom`, the same source as `v7`; no new crate) | domain; protocol; engine; artifacts (staging file names, T2.12); client (request ids, T3.1) | Low (randomness and clock only inside `SystemIds`, the pipe name and staging names) | added (T0.4) |
| sha2 0.11.1 (MIT OR Apache-2.0) | SHA-256 for action digests, event hashes and payload hashes (`Sha256::digest`, checked on docs.rs) | ledger; content versions in context manifests (`delego-context`, T2.11); the content store (`delego-artifacts`, T2.12); inbox file hashes in the engine (`inbox.add`, T3.9); skill package digests (`delego-skills`, T2.15) | High | added (T0.5) |
| RFC 8785 implementation | Canonical JSON for action digests | domain (`canonical`), used by ledger | High | **in-house** (T0.5): ~200 lines over `serde_json::Value`, tested with the RFC 8785 vectors (sections 3.2.2–3.2.4, Appendix B) and property tests; no third-party JCS crate |
| JSON Schema validation of tool arguments | Step 2 of §8.3 | tools | High | **in-house subset** (T1.7): `type`, `properties`, `required`, `additionalProperties: false` (mandatory), `items`, `minItems`/`maxItems`, `minLength`/`maxLength`, string `enum`, `minimum`/`maximum`. Schemas outside it are refused at registration, so no keyword looks enforced without being enforced. Revisit when MCP tool schemas arrive (M2+): widen the subset or adopt a full validator |
| rusqlite 0.41.1 (MIT), feature `bundled` (libsqlite3-sys 0.39.1, MIT; SQLite 3.54.1 is public domain) | SQLite access; bundled build checked on 1 Nov 2026: `ENABLE_FTS5`, STRICT tables, `THREADSAFE=1`; API checked on docs.rs (`transaction_with_behavior(Immediate)`, `busy_timeout`, `pragma_update`) | storage | High | added (T1.1) |
| reqwest =0.13.5 (MIT OR Apache-2.0), `default-features = false`, feature `rustls-no-provider` only (no `system-proxy`, no `http2`) | The HTTP client of `delego-models`: `no_proxy()`, the address-checking resolver (`dns_resolver`), a same-origin redirect policy, connect, idle and total timeouts, `Response::remote_addr` for the connected address (T2.2) | models | High | added (T2.2) |
| rustls-platform-verifier 0.7.1 (MIT OR Apache-2.0) | TLS verification through the Windows certificate store, with revocation, instead of bundled roots; already a dependency of reqwest's rustls features | models, tools | High | in the graph through reqwest (T2.2); its use for certificate checks against the Windows store is confirmed with the first HTTPS adapter test (T2.4) |
| rustls 0.23.46 (Apache-2.0 OR ISC OR MIT), `default-features = false`, features `ring`, `std`, `tls12`; with ring 0.17.14 (Apache-2.0 AND ISC) as its crypto provider | TLS for reqwest; ring installed as the process-wide provider before a client is built. Chosen over aws-lc-rs (reqwest's default), which needs NASM on Windows (T2.0); verified: aws-lc-rs is not in the graph | models | High | added (T2.2) |
| url 2.5.8 (MIT OR Apache-2.0) | Parsing a request URL to check its scheme, credentials and literal address before sending (already in the graph through reqwest) | models | Medium | added (T2.2) |
| rmcp | Official MCP Rust SDK | mcp (M5) | High | candidate (pin exact 3.x, client side only, without `reqwest`; ADR-014 amended 14 Nov 2026) |
| windows-sys 0.61.2 (MIT OR Apache-2.0), features `Win32_Foundation`, `Win32_Security`, `Win32_Security_Authorization`, `Win32_Security_Credentials`, `Win32_Security_Cryptography`, `Win32_System_JobObjects`, `Win32_System_Pipes`, `Win32_System_Threading` | Raw Win32 bindings: pipe security descriptor, client/server process ids, token user SID, process image path, job objects; Credential Manager and DPAPI (T2.1). The version already in the graph through Tauri; signatures read from its source. The `windows` crate (COM wrappers) is used only for the file dialog (next row). Accepted by Silviu on 7 Nov 2026 (T3.0), added with the task that uses each: `Win32_UI_Controls` and `Win32_UI_WindowsAndMessaging` (the task dialog of the native confirmation; behind delego-win's `dialogs` feature, which only the desktop enables; added T3.4), `Win32_System_Com` (`CoTaskMemFree` after the credential prompt) and `Win32_Graphics_Gdi` (`CREDUI_INFOW` and the prompt function are compiled only with it: the banner is an `HBITMAP`), both behind `dialogs`, added T3.8 | delego-win | Critical (`unsafe`) | added (T1.9) |
| windows 0.62.2 (MIT OR Apache-2.0), features `Win32_Foundation`, `Win32_System_Com`, `Win32_UI_Shell`, `Win32_UI_Shell_Common`; optional, only through delego-win's `dialogs` feature | COM wrappers for the Common Item Dialog (`IFileOpenDialog`), the file and folder picker Microsoft recommends instead of `GetOpenFileNameW` (sources.md, T3.0): `delego_win::files::choose`. Already in the graph through Tauri and WebView2, so nothing new is downloaded; signatures read from its source (0.62.2) | delego-win (used by the desktop only) | Critical (`unsafe`) | accepted by Silviu 7 Nov 2026 (T3.0), added T3.7 |
| tauri-plugin-dialog 2.8.4 | Message and file dialogs | desktop | — | **not used** (T3.0): the native dialogs are called directly in `delego-win`; the plugin would bring `tauri-plugin-fs` and `rfd`, and has no password input |
| keyring (+ Windows backend) | Credential Manager access | secrets | Critical | **not used** (T2.1): Credential Manager is called directly through windows-sys in `delego-win` (four functions), ADR-021 |
| tracing 0.1.44 (MIT) | Structured logging macros | engine; later all | Medium (redaction) | added (T0.7) |
| tracing-subscriber 0.3.23 (MIT), `default-features = false`, features `fmt`, `json`, `std` | JSON log lines to a file whose path the binary passes in (`fmt().json().with_writer(File)`, checked on docs.rs) | observability | Medium (redaction) | added (T0.7) |
| clap 4.6.7 (MIT OR Apache-2.0), feature `derive` | Argument parsing for `delego-engine` (`--role`, `--data-dir`, `--log-dir`, the `ctl` subcommands) | engine | Low | added (T0.7) |
| thiserror | Error types | all | Low | candidate |
| proptest 1.12.0 (MIT OR Apache-2.0) | Property tests | dev-dependency of domain, ledger | Low | added (T0.5) |
| cargo-fuzz 0.13.2 (tool), with the pinned toolchain `nightly-2026-11-01` | Fuzzing the frame decoder and the SSE parser; not in CI (needs nightly) | dev | Low | installed locally (T2.3) |
| cargo-llvm-cov 0.9.1 (tool, Apache-2.0 OR MIT) + rustup component llvm-tools | Coverage measurement (T1.3: policy coverage) | local, on demand | Low | added (T1.3); not in CI |
| cargo-deny 0.20.2 (tool, MIT OR Apache-2.0) | Licences, bans, advisories, sources (`deny.toml`) | CI, local | High | added (T0.2; installed with `cargo install --locked`, version pinned in `.github/workflows/ci.yml`) |
| cargo-audit 0.22.2 (tool, MIT OR Apache-2.0) | RustSec advisory check of `Cargo.lock` | CI, local | High | added (T0.2; same) |
| actions/checkout v7.0.1, actions/cache v6.1.0 (GitHub Actions) | CI checkout and caching | CI | High (runs in CI with repository access) | added (T0.2; pinned to full commit SHA `3d3c42e…` and `55cc834…`) |
| tauri =2.12.5, tauri-build =2.7.4 (MIT OR Apache-2.0) | Desktop shell: the shell's commands since T3.2, no plugins, no updater plugin (ADR-030). Latest stable on crates.io on 1 Nov 2026; a 3.0 alpha exists since (T3.0). Feature `test` (Tauri's mock runtime and IPC test helpers) only in the desktop's dev-dependencies, for the Q8 tests; the release-tree architecture test refuses it in a release build | desktop (`apps/desktop/src-tauri`) | High | added (T0.8), exact pins |
| @tauri-apps/cli 2.12.4 (npm, exact) | Builds the desktop app (`npm run tauri build`) | desktop, dev | Medium | added (T0.8) |
| @tauri-apps/api 2.12.4 (npm, exact; Apache-2.0 OR MIT; no dependencies of its own) | Frontend bridge: `invoke` and `Channel` from `@tauri-apps/api/core`; the same version as the CLI | desktop | Medium | accepted by Silviu 7 Nov 2026 (T3.0), added (T3.2) |
| react 19.3.1, react-dom 19.3.1, @types/react 19.3.0, @types/react-dom 19.3.0 (npm, exact) | UI | desktop | Medium | added (T0.8) |
| lucide-react 1.61.0 (npm, exact; ISC; no runtime dependencies, peer `react`; published 21 Oct 2026 with an npm provenance attestation, checked 8 Nov 2026 with `npm view`) | Icons of the UX foundation (`ux.md` §6): one React component per icon, imported by name so only the icons used reach the bundle. Chosen at least two weeks old (the latest, 1.70.0, was two days old); updates follow the same rule | desktop | Low (static SVG components, no network, no `dangerouslySetInnerHTML` in our use) | added (T3.6a) |
| typescript 6.0.3, vite 8.3.5, @vitejs/plugin-react 6.1.2 (npm, exact, dev) | Type check and frontend build. TypeScript stays on the 6.x line the Tauri template uses; 7.x is the native rewrite | desktop, dev | Medium | added (T0.8) |
| create-tauri-app 4.7.5 (npm, run once) | Scaffolded the desktop skeleton in a scratch directory; every generated file was read before adoption, `tauri-plugin-opener`, the demo command and `core:default` were removed | — | Low | used once (T0.8), not a dependency |

Update policy (default): patch updates monthly after `cargo audit`/`npm audit`; minor updates per milestone with tests; major updates only with a reason in the PR. Security advisories: immediately.
