# Sources

Facts in the design documents that describe third-party behaviour come from these sources. "Checked" is the date the page was read. Documentation changes; re-check before relying on a fact in code, and update this file.

## Model providers and local runtimes (checked 31 Oct 2026)

| Topic | Source | Used for |
| --- | --- | --- |
| OpenAI Responses vs Chat Completions; GPT-5.4+ tool calling with reasoning only in Responses; GPT-6 Astra / 6.1 Sol need Responses for tools; `store: false` with encrypted reasoning items | [OpenAI — Migrate to the Responses API](https://developers.openai.com/api/docs/guides/migrate-to-responses) | `model-gateway.md` §2, §7 |
| Ollama Anthropic compatibility and its unsupported fields | [Ollama — Anthropic compatibility](https://docs.ollama.com/api/anthropic-compatibility) | §2.1 |
| Ollama OpenAI compatibility, endpoints and limits | [Ollama — OpenAI compatibility](https://docs.ollama.com/api/openai-compatibility) (read via a compatibility summary; re-read the original before M2) | §2.1 |
| LM Studio OpenAI- and Anthropic-compatible endpoints; structured output limits for small models | [LM Studio developer docs](https://lmstudio.ai/docs/developer) · [Structured output](https://lmstudio.ai/docs/developer/openai-compat/structured-output) | §2.1, §11 |
| DeepSeek OpenAI and Anthropic base URLs; model-name changes | [DeepSeek API docs](https://api-docs.deepseek.com/) | §2.1, providers example |
| DeepSeek Anthropic-compatible field gaps | [DeepSeek — Anthropic API guide](https://api-docs.deepseek.com/guides/anthropic_api) (read via a compatibility summary; re-read before M2) | §2.1 |
| Qwen through Alibaba Cloud Model Studio, OpenAI-compatible mode, regional base URLs | [Model Studio OpenAI compatibility](https://www.alibabacloud.com/help/en/model-studio/compatibility-of-openai-with-dashscope) (regional URLs read from secondary guides; confirm in the console) | §2.1, providers example |
| No official Anthropic SDK for Rust | [Anthropic client SDKs overview](https://platform.claude.com/docs/en/cli-sdks-libraries/overview) (as reported by a secondary listing; re-check) | ADR-005 (background only: ADR-027 rules out vendor SDKs anyway) |
| Gemini OpenAI-compatible endpoint: base URL `https://generativelanguage.googleapis.com/v1beta/openai/`, `Authorization: Bearer`, Chat Completions with streaming and tools, `/models`, `reasoning_effort` mapping, thought signatures supported in Chat Completions, unsupported parameters silently ignored (image generation); no Responses API documented. Checked 1 Nov 2026 | [Google AI — OpenAI compatibility](https://ai.google.dev/gemini-api/docs/openai) (the thought-signatures page itself not read yet) | `model-gateway.md` §2.1, T0.10 |
| **Verified empirically** against Gemini (`gemini-3.8-flash`, OpenAI-compatible endpoint, 1 Nov 2026): error body is a JSON array; invalid key gives HTTP 400; 503 under load; thought signatures on every assistant message and inside tool calls; streamed tool calls in one chunk ending with `finish_reason` "stop"; hidden thinking tokens only in `total_tokens`; no `usage` in streams by default | Recorded fixtures in `fixtures/providers/openai-chat/gemini/` | `model-gateway.md` §2.1, M2 adapter |

## Windows and Rust platform (checked 31 Oct 2026)

| Topic | Source | Used for |
| --- | --- | --- |
| Default named-pipe security grants Everyone read access; remote reachability | [Microsoft — Named Pipe Security and Access Rights](https://learn.microsoft.com/windows/win32/ipc/named-pipe-security-and-access-rights) · [Named Pipes](https://learn.microsoft.com/windows/win32/ipc/named-pipes) | `security.md` §6 |
| `GetNamedPipeClientProcessId`, `GetNamedPipeServerProcessId` | [Microsoft — Pipe Functions](https://learn.microsoft.com/windows/win32/ipc/pipe-functions) | `security.md` §6 |
| DPAPI scope (same user, same machine) | [Microsoft — CryptProtectData](https://learn.microsoft.com/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata) | ADR-021, ADR-024 |
| Tokio `ServerOptions`: `first_pipe_instance`, `reject_remote_clients`, `create_with_security_attributes_raw` (unsafe) — tokio 1.54.1 | [docs.rs — tokio ServerOptions](https://docs.rs/tokio/latest/tokio/net/windows/named_pipe/struct.ServerOptions.html) | `security.md` §6 |
| Tauri 2 sidecars (`bundle.externalBin`) and capabilities | [Tauri — Embedding External Binaries](https://v2.tauri.app/develop/sidecar) | ADR-002, ADR-007 |
| Tauri release line (2.11.x observed; no Tauri 3 release found) | [Tauri releases](https://tauri.app/release/) | ADR-007 |
| Official Rust MCP SDK `rmcp` (1.x) | [modelcontextprotocol/rust-sdk](https://github.com/modelcontextprotocol/rust-sdk) | ADR-014 |
| `keyring` crate Windows backend; thread-ordering warning | [docs.rs — keyring](https://docs.rs/crate/keyring/=3.6.3) · [windows-native-keyring-store](https://docs.rs/windows-native-keyring-store) | ADR-021 |

## Rust toolchain and Cargo (checked 1 Nov 2026, T0.1)

| Topic | Source | Used for |
| --- | --- | --- |
| Current stable Rust is 1.99.1 (2026-10-13) | [channel-rust-stable.toml](https://static.rust-lang.org/dist/channel-rust-stable.toml) (manifest date 2026-10-15) | `rust-toolchain.toml` |
| `[lints]`, `[workspace.lints]`, `lints.workspace = true` | [Cargo — manifest `[lints]`](https://doc.rust-lang.org/cargo/reference/manifest.html#the-lints-section) · [Cargo — workspace lints](https://doc.rust-lang.org/cargo/reference/workspaces.html#the-lints-table) | T0.1 |
| Not in the docs, **verified empirically** on 1.99.1: Cargo rejects `lints.workspace = true` combined with crate-level lint entries ("cannot override `workspace.lints` in `lints`"); an inherited `forbid` makes an inner `#[allow(unsafe_code)]` fail with E0453; a crate-level `deny` plus `#[allow(unsafe_code)]` on a function compiles | Probe workspace, reproduced in the real workspace with deliberate violations | `crates/delego-win/Cargo.toml` |
| **Verified empirically** on Rust 1.99.1 / clippy 0.1.99 (T0.3): a crate without its own `clippy.toml` uses the workspace root's; a crate's own `clippy.toml` *replaces* the root one (no merging); `disallowed-types` and `disallowed-methods` entries with a `path` and `reason` work for std types and trait methods (`std::net::ToSocketAddrs::to_socket_addrs`); a path to a crate that is not in the graph produces no warning, but a path that does not resolve in a crate that is in the graph does warn (found at the decisions commit: tokio comes with Tauri without its `net` feature); `allow-invalid = true` on those entries silences it | Probe workspace, then deliberate violations in `delego-domain` (fails) and `delego-models` (passes) | root `clippy.toml`, T0.3 |
| cargo-deny 0.20.2 configuration keys; `allow-wildcard-paths` lets private crates use path dependencies while `wildcards = "deny"` | `cargo deny init` template of the installed version; [cargo-deny book — bans](https://embarkstudios.github.io/cargo-deny/checks/bans/cfg.html) | `deny.toml`, T0.2 |
| `cargo tree -e normal,build --prefix none -f "{p}\|{f}"` prints one package per line with its enabled features | `cargo tree --help` on 1.99.1 and a sample run | Q7 release-tree test |

## Canonical JSON and digests (checked 1 Nov 2026, T0.5)

| Topic | Source | Used for |
| --- | --- | --- |
| JCS rules and test vectors: §3.2.2 sample input, §3.2.3 sorting data, §3.2.4 exact output bytes, Appendix B number table | [RFC 8785 text](https://www.rfc-editor.org/rfc/rfc8785.txt), read in full | `delego_domain::canonical` tests |
| **Verified empirically**: Rust's `{:e}` gives the shortest round-trip digits but rounds an exact halfway case up, where ECMA-262 Note 2 takes the even digit (RFC Appendix B note 4: 1424953923781206.25 → `…206.2`; Rust gives `…206.3`) | RFC vector failed before the fix | `shortest_digits` tie correction |
| **Verified empirically**: `serde_json` 1.0.154 parses floats best-effort by default and can be one ULP off (`-0.00021861871005822198` came back as another double); the `float_roundtrip` feature (in its manifest) parses with correct rounding | Property tests failed before the feature was enabled | workspace `serde_json` features |
| **Verified empirically**: `serde_json::Value` keeps the last of duplicate object members silently | Scratch program | M1 T1.7 (reject duplicates) |
| Delego's number output equals V8 `JSON.stringify` on 1,016,384 doubles (random bit patterns from a fixed seed plus edge families), 0 mismatches; 4,026 of them kept as a CI regression set | Node v24.20.0, V8 13.6.233.17; `tools/jcs-v8-samples/gen.mjs` | `crates/delego-domain/tests/data/jcs-v8-numbers.txt` |
| SHA-256 one-shot API and the "hello world" vector | [docs.rs — sha2 0.11.1](https://docs.rs/sha2/0.11.1/sha2/) | `delego_ledger::digest` |

## SQLite (checked 1 Nov 2026, T1.1)

| Topic | Source | Used for |
| --- | --- | --- |
| `SQLITE_BUSY_SNAPSHOT`: in WAL mode, promoting a read transaction to a write fails when another connection wrote in between; `BEGIN IMMEDIATE` starts the write transaction at once | [sqlite.org — result codes](https://www.sqlite.org/rescode.html) · [sqlite.org — transactions](https://www.sqlite.org/lang_transaction.html) | `architecture.md` §11.1, `delego-storage` writer |
| Bundled SQLite 3.54.1 (rusqlite 0.41.1): `ENABLE_FTS5`, STRICT tables, `THREADSAFE=1` | `PRAGMA compile_options` and a probe program; FTS5 kept as a storage test | T1.1, M2 retrieval |
| **Verified empirically**: two processes, 150 read-then-write transactions each through `BEGIN IMMEDIATE`, no failure and no lost row | `crates/delego-storage/tests/contention.rs` | T1.1 |
| `PRAGMA data_version`: compared on the same connection, it changes only after another connection (any process) committed; own commits do not change it | [sqlite.org — pragma data_version](https://www.sqlite.org/pragma.html#pragma_data_version); kept as a storage test | §10.4, T1.2 |

## To verify (added 1 Nov 2026 for v0.3.1, not yet read)

These facts were used in v0.3.1 from general knowledge. Read the source and move the row to the right section with its date before the task that depends on it.

| Topic | Where to check | Needed by |
| --- | --- | --- |
| `reqwest` uses system proxies by default (environment; possibly Windows settings); `ClientBuilder::no_proxy()`; custom DNS resolver hook | docs.rs — reqwest `ClientBuilder`, `Proxy` | `security.md` §11, M2 |
| `tokio::net::windows::named_pipe` requires the `net` feature | docs.rs — tokio feature flags | §6 network rule |
| cargo-deny per-crate licence exceptions and `[bans]` syntax | cargo-deny book | T0.2, ADR-029 |
| Licences of `option-ext`, `webpki-roots`, `rustls-platform-verifier` | crates.io / repositories | ADR-029 |
| Token user SID of another process (`OpenProcess`, `OpenProcessToken`, `GetTokenInformation(TokenUser)`) and access rules | learn.microsoft.com — Win32 security | `security.md` §6, T1.9 |
| Job objects with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`; whether Tauri/WebView2 put children in a job | learn.microsoft.com — Job Objects; Tauri docs/issues | §5.1, §5.2, T0.8 |
| AppContainer process isolation without administrator rights | learn.microsoft.com — AppContainer isolation | ADR-028 |
| Windows Hello user-presence verification from a Win32 app (`UserConsentVerifier` and its interop interface) | learn.microsoft.com | ADR-012 |
| Windows 11 agent features (agent workspace, agent accounts, on-device MCP registry): status | Microsoft documentation and announcements | ADR-028 |
| Model identity fields: local server model digests (for example Ollama), provider-reported fingerprints or versions | each provider's API reference | `model-gateway.md` §5.1 |
| `AGENTS.md` convention; Claude Code `@path` imports in `CLAUDE.md` | agents.md; Claude Code memory documentation | ADR-027 |
| CaMeL ("Defeating Prompt Injections by Design", Google DeepMind, 2025) | arXiv | `ideas.md` |

## Standards

| Topic | Source |
| --- | --- |
| OAuth 2.0 for Native Apps | [RFC 8252](https://www.rfc-editor.org/rfc/rfc8252) |
| PKCE | [RFC 7636](https://www.rfc-editor.org/rfc/rfc7636) |
| JSON Canonicalization Scheme | [RFC 8785](https://www.rfc-editor.org/rfc/rfc8785) |
| Agent Skills | [agentskills.io specification](https://agentskills.io/specification) |
| MCP security best practices | [modelcontextprotocol.io](https://modelcontextprotocol.io/docs/2026-07-28/tutorials/security/security_best_practices) |
| OWASP Top 10 for Agentic Applications 2026 | [genai.owasp.org](https://genai.owasp.org/resource/owasp-top-10-for-agentic-applications-for-2026/) |
| Meta "Agents Rule of Two" | [Simon Willison's summary](https://simonw.substack.com/p/new-prompt-injection-papers-agents) |

## Earlier design inputs

- Project X brief and Helpdesk brief (31 Oct 2026)
- Project X architecture review (Codex) and Claude review
- Delego Architecture Specification v0.2
