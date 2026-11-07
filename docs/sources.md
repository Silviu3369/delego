# Sources

Facts in the design documents that describe third-party behaviour come from these sources. "Checked" is the date the page was read. Documentation changes; re-check before relying on a fact in code, and update this file.

## Model providers, re-checked for M2 (1 Nov 2026, T2.0)

Read from each provider's current documentation. Rows here replace the 31 Oct rows below where they disagree.

| Topic | Source | Used for |
| --- | --- | --- |
| OpenAI: Chat Completions "remains supported, Responses is recommended for all new projects"; from GPT-5.4 Chat Completions has no tool calling with `reasoning_effort` other than `none`; GPT-6 Astra and GPT-6.1 Sol need Responses for tool calling; `store: false`; reasoning items include `encrypted_content` by default; replay every returned reasoning item; dropping reasoning, function call or function call output items is a listed migration error, as is a function result without its `call_id`. No last-updated date on the page | [OpenAI — Migrate to the Responses API](https://developers.openai.com/api/docs/guides/migrate-to-responses) | `model-gateway.md` §2, §7; T2.6 |
| OpenAI Responses function-call streaming: `response.output_item.added` per call, `response.function_call_arguments.delta` (by `item_id`/`output_index`), `response.function_call_arguments.done`, `response.output_item.done`; strict mode requires `additionalProperties: false` on every object and **every property in `required`**, Responses normalises to strict when `strict` is omitted, Chat Completions stays non-strict by default; `parallel_tool_calls: false` gives zero or one call. Function-name character rules are not stated on the page | [OpenAI — Function calling](https://developers.openai.com/api/docs/guides/function-calling) · [Streaming responses](https://developers.openai.com/api/docs/guides/streaming-responses) (the full event list: read for T2.6 in the OpenAPI specification, below) | T2.6, `schema_dialect` |
| Anthropic Messages streaming: `message_start`, per content block `content_block_start` / `content_block_delta` / `content_block_stop`, `message_delta`, `message_stop`, any number of `ping`; delta types `text_delta`, `input_json_delta` (tool input as `partial_json` fragments), `thinking_delta`, and a `signature_delta` just before a thinking block's `content_block_stop`; `error` events may arrive mid-stream (`overloaded_error`, the streaming form of HTTP 529); "new event types may be added, and your code should handle unknown event types gracefully"; a `fallback` content block (start and stop, no deltas) marks a server-side model fallback | [Claude — Streaming messages](https://platform.claude.com/docs/en/build-with-claude/streaming) | T2.3, T2.5 |
| Gemini OpenAI compatibility, page updated 2026-10-28: base `https://generativelanguage.googleapis.com/v1beta/openai/`, `Authorization: Bearer`; chat completions, streaming, tools, structured output (`response_format`), embeddings, batch, `/models`; no Responses API mentioned; "silently ignored" stated for image generation parameters only; `reasoning_effort` mapping table, cannot be combined with `thinking_level`/`thinking_budget`; "Gemini 3 supports OpenAI compatibility for thought signatures in chat completion APIs"; a streaming example uses `stream_options.include_usage`; still beta | [Google AI — OpenAI compatibility](https://ai.google.dev/gemini-api/docs/openai) | `model-gateway.md` §2.1; T2.4 |
| Gemini thought signatures: the old page moved to the Thinking guide (updated 2026-10-14), which covers the Interactions API: in stateless use "You MUST always resend all `thought` blocks exactly as they were received". It does not cover the OpenAI-compatible fields | [Google AI — Thinking](https://ai.google.dev/gemini-api/docs/thinking) | T2.4 |
| Gemini OpenAI-compatible thought signatures, **secondary sources only**: the signature sits in `extra_content.google.thought_signature` of a tool call; Gemini 3 answers HTTP 400 when it is missing on the next turn; in a parallel batch only the first call carries one; the compatible API wants parallel calls merged into one assistant message | Google AI developer forum threads; LiteLLM and CAMEL documentation; Helix blog (found by search, 1 Nov 2026) | T2.4 (echo always; confirm by recording) |
| Ollama OpenAI compatibility (original page re-read): local `http://localhost:11434/v1/` (key ignored), cloud `https://ollama.com/v1`; endpoints `/v1/chat/completions`, `/v1/completions`, `/v1/models`, `/v1/embeddings`, `/v1/responses` (since v0.13.3, "Only the non-stateful flavor is supported"), audio; chat fields supported incl. `response_format`, `stream_options`, `tools`, `reasoning_effort`; not supported: `tool_choice`, `logit_bias`, `user`, `n`, logprobs; images base64 only, no image URLs | [Ollama — OpenAI compatibility](https://docs.ollama.com/api/openai-compatibility) | `model-gateway.md` §2, §2.1 |
| Ollama Anthropic compatibility: local base `http://localhost:11434` + `/v1/messages`, cloud `https://ollama.com/v1/messages` (needs `Authorization: Bearer`, not only `x-api-key`; rejects `anthropic-version` before `2023-06-01`); not supported: `tool_choice`, `metadata`, `count_tokens`, prompt caching, batches, citations, PDF `document` blocks; thinking `budget_tokens` accepted but not enforced; token counts approximate; the page both lists `error` stream events and says streamed errors "return HTTP status" | [Ollama — Anthropic compatibility](https://docs.ollama.com/api/anthropic-compatibility) | §2.1, T2.5 |
| Ollama model identity: `GET /api/tags` gives each model a `digest`, "SHA256 digest identifier of the model contents" (64 hex characters in the example), with `modified_at`, `size`, format and quantisation | [Ollama — List models](https://docs.ollama.com/api/tags) | `model-gateway.md` §5.1 |
| LM Studio: native REST API, OpenAI-compatible (chat completions, completions, embeddings, models, **Responses**, structured output, tool use) and Anthropic-compatible Messages; examples on port 1234; structured output: "Not all models are capable of structured output, particularly LLMs below 7B parameters" | [LM Studio developer docs](https://lmstudio.ai/docs/developer) · [Structured output](https://lmstudio.ai/docs/developer/openai-compat/structured-output) | §2, §2.1 |
| DeepSeek: OpenAI base `https://api.deepseek.com`, Anthropic base `https://api.deepseek.com/anthropic`; current names `deepseek-flash` (now served by DeepSeek-V4.1-Flash-1017) and `deepseek-v4-pro`; legacy names still accepted but their models retired. No date on the page | [DeepSeek API docs](https://api-docs.deepseek.com/) | §2.1 |
| DeepSeek Anthropic compatibility (original re-read): ignored `top_k`, `thinking.budget_tokens`, `cache_control`, `anthropic-version`, `service_tier`, `container`, `mcp_servers`; `tool_choice` `any` is treated as `auto` (does not force), `tool` returns 400 in thinking mode, `disable_parallel_tool_use` ignored; `document`, `search_result`, `redacted_thinking` blocks not supported; images partial (`deepseek-v4-pro` replaces them with "[Unsupported Image]") | [DeepSeek — Anthropic API](https://api-docs.deepseek.com/guides/anthropic_api) | §2.1, T2.5 |
| Qwen (Model Studio), OpenAI-compatible: base URLs are now per workspace and region, `https://{WorkspaceId}.<region>.maas.aliyuncs.com/compatible-mode/v1` (Singapore `ap-southeast-1`, Virginia `us-east-1`, Hong Kong `cn-hongkong`, Tokyo `ap-northeast-1`; the Beijing entry on the page is inconsistent); a key works only in its region (HTTP 401 `invalid_api_key` otherwise); only Chat Completions documented; **`tools` cannot be used with `stream=True`**; tools needed on both the call and the result turn; only `messages[0]` may be `system`; `system_fingerprint` is empty | [Model Studio — OpenAI compatibility](https://www.alibabacloud.com/help/en/model-studio/compatibility-of-openai-with-dashscope) | §2.1 |

## HTTP and TLS stack (checked 1 Nov 2026, T2.0)

| Topic | Source | Used for |
| --- | --- | --- |
| reqwest 0.13.5: `ClientBuilder::no_proxy()` clears all proxies and "also disables the automatic usage of the “system” proxy"; the system proxy is used automatically by default; `dns_resolver<R: IntoResolve>` overrides resolution; redirects default to at most 10 and are set with `redirect(Policy)`; `connect_timeout`, `timeout` (whole request including body), `read_timeout`; `https_only`; `tls_backend_rustls()` (old `use_rustls_tls` deprecated); `tls_certs_only` / `tls_certs_merge` | [docs.rs — reqwest ClientBuilder](https://docs.rs/reqwest/0.13.5/reqwest/struct.ClientBuilder.html) | `security.md` §11, T2.2 |
| reqwest 0.13.5 features: default = `charset`, `default-tls` (rustls), `http2`, `system-proxy`; `rustls` brings the aws-lc-rs provider and `rustls-platform-verifier`; `rustls-no-provider` the verifier without a provider; `stream` is needed for `Response::bytes_stream` | [docs.rs — reqwest features](https://docs.rs/crate/reqwest/0.13.5/features) · [Response](https://docs.rs/reqwest/0.13.5/reqwest/struct.Response.html) | T2.2 |
| `reqwest::dns::Resolve::resolve(&self, Name) -> Resolving`, a future of `SocketAddr`s; an explicit port in the URL overrides the returned port. `Response::remote_addr() -> Option<SocketAddr>`, "the remote address used to get this Response" | [docs.rs — Resolve](https://docs.rs/reqwest/0.13.5/reqwest/dns/trait.Resolve.html) · Response | `security.md` §11 (check at connect time), T2.2 |
| rustls-platform-verifier 0.7.1 (2026-09-24), MIT OR Apache-2.0: on Windows verifies through the Windows certificate store and CryptoAPI, with revocation; `ClientConfig::with_platform_verifier()` | [docs.rs — rustls-platform-verifier](https://docs.rs/crate/rustls-platform-verifier/latest) · crates.io | ADR-029 |
| aws-lc-sys 0.47.0 licence: ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) (all on the allow-list); on Windows x86-64 it needs a C compiler and **NASM**, with prebuilt NASM objects only as an opt-in fallback | crates.io · [aws-lc-rs — Windows requirements](https://aws.github.io/aws-lc-rs/requirements/windows.html) | T2.2 (provider choice) |
| ring 0.17.14, Apache-2.0 AND ISC | crates.io | T2.2 (provider choice) |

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
| FTS5 (checked 2 Nov 2026, T2.13): with an external content table "it is the responsibility of the user to ensure that the contents of the full-text index are consistent" with it; a row is removed with the `'delete'` command and the old values; in a query string a double quote is escaped by doubling it; `bm25()`: "the better the match, the numerically smaller the value"; `integrity-check` compares with the external content only when `rank` is 1; `unicode61` `remove_diacritics 2` removes diacritics from all Latin characters | [sqlite.org — FTS5](https://sqlite.org/fts5.html); the integrity check kept as a retrieval test | `delego-retrieval`, migration 0006 |
| `PRAGMA data_version`: compared on the same connection, it changes only after another connection (any process) committed; own commits do not change it | [sqlite.org — pragma data_version](https://www.sqlite.org/pragma.html#pragma_data_version); kept as a storage test | §10.4, T1.2 |

## Windows identity and jobs (verified by implementation, T1.9)

| Topic | Source | Used for |
| --- | --- | --- |
| **Verified empirically**: the token user SID of another process through `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)`, `OpenProcessToken(TOKEN_QUERY)`, `GetTokenInformation(TokenUser)`; the image path through `QueryFullProcessImageNameW`; `tokio::net::windows::named_pipe` needs tokio's `net` feature; a kill-on-close job stops its processes when the last handle closes (exit code 0); `CREATE_BREAKAWAY_FROM_JOB` fails with access denied in a job without `JOB_OBJECT_LIMIT_BREAKAWAY_OK`, and with nested jobs a process leaves only up to the first job that forbids it; Windows writes the local administrator's SID as `LA` in SDDL | `crates/delego-win` and its tests, windows-sys 0.61.2 source | `security.md` §6, `architecture.md` §5.1 |

## Server-sent events and fuzzing (checked 2 Nov 2026, T2.3)

| Topic | Source | Used for |
| --- | --- | --- |
| Event stream grammar (`bom`, `comment`, `field`, `end-of-line` = CRLF / CR / LF) and interpretation: blank line dispatches, `:` starts a comment, the first colon splits name and value, one leading space removed, `event` / `data` / `id` (ignored if it contains NULL) / `retry` (ASCII digits only), other names ignored, an empty data buffer dispatches nothing, the trailing LF is removed, the type defaults to `message`, the last id carries over, an event not closed by a blank line at the end is discarded; four example streams | [WHATWG HTML — Server-sent events §9.2.5–9.2.6](https://html.spec.whatwg.org/multipage/server-sent-events.html) | `delego_models::sse` and its tests |
| **Verified empirically**: cargo-fuzz 0.13.2 on Windows with MSVC needs the AddressSanitizer runtime (`clang_rt.asan_dynamic-x86_64.dll`, in Visual Studio Build Tools) on PATH, or the target exits with `STATUS_DLL_NOT_FOUND`; `--sanitizer none` fails to link (unresolved `__sancov_pcs`) | Local runs, nightly-2026-11-01 | `AGENTS.md` commands |

## Model gateway, verified by implementation (2 Nov 2026, T2.4)

| Topic | Source | Used for |
| --- | --- | --- |
| reqwest with `rustls-no-provider` and the ring provider verifies server certificates through the platform verifier: a loopback HTTPS server with a self-signed certificate fails the connection with an unknown-issuer certificate error before any request byte; with `danger_accept_invalid_certs(true)` the same test fails, so it tests the check | `crates/delego-models/tests/tls.rs` | `security.md` §11 |
| A streamed call to `https://generativelanguage.googleapis.com/v1beta/openai` (`openai-chat`, the recorded model) through `HttpGateway` succeeded over IPv6 with the Windows certificate store: text, one opaque state on the final delta, the model identity, finish `stop`, no usage (not asked for) | Live check, `examples/live_check.rs`, 2 Nov 2026 | T2.4 |
| The same endpoint with `stream_options.include_usage`: two attempts timed out at 120 s, after which every call (with or without it) got HTTP 503 "high demand" within 2 s. Undecided whether the option or the load caused the timeouts | Live check, 2 Nov 2026 | `AdapterOptions::stream_usage` stays off by default |

## Messages API, read for the `anthropic-messages` adapter (2 Nov 2026, T2.5)

The fixtures in `fixtures/providers/anthropic-messages/documentation/` are these pages' examples.

| Topic | Source | Used for |
| --- | --- | --- |
| Stream flow: `message_start` (Message with empty `content`), per block `content_block_start` / `content_block_delta` / `content_block_stop` with an `index` matching the final `content` array, one or more `message_delta`, `message_stop`; any number of `ping`; usage in `message_delta` is **cumulative**; `error` events (e.g. `overloaded_error`, the streaming form of HTTP 529) may arrive after a 200; new event types may be added and must be handled gracefully; deltas `text_delta`, `input_json_delta` (`partial_json`, the final `input` is always an object), `thinking_delta`, and `signature_delta` just before a thinking block's stop; with `display: "omitted"` a thinking block streams an empty `thinking_delta` and its signature; three full example streams (text, tool use, thinking); requests send `anthropic-version: 2023-06-01` and `x-api-key` | [Streaming messages](https://platform.claude.com/docs/en/build-with-claude/streaming) | T2.5 decoder, fixtures |
| Errors: 400 `invalid_request_error`, 401 `authentication_error`, 402 `billing_error`, 403 `permission_error`, 404 `not_found_error`, 409 `conflict_error`, 413 `request_too_large`, 429 `rate_limit_error` (a spend-cap 429 has no `retry-after`), 500 `api_error`, 504 `timeout_error`, 529 `overloaded_error`; body `{"type": "error", "error": {"type", "message"}, "request_id"}`; error types "may expand"; a `request-id` header on every response; thinking blocks of the latest assistant message that were edited, reordered, filtered or rebuilt are refused with 400 | [Claude API errors](https://platform.claude.com/docs/en/api/errors) | `map_error`, §9 |
| Tool calls: `tool_use` blocks (`id`, `name`, `input`), `stop_reason` `tool_use`; results as `tool_result` blocks (`tool_use_id`, optional `content` string or blocks, optional `is_error`) in a user message that immediately follows, **tool results first** in that message; a full example response with a text block and a `tool_use` block | [Handle tool calls](https://platform.claude.com/docs/en/agents-and-tools/tool-use/handle-tool-calls) | T2.5 request building, fixtures |
| `stop_reason` values: `end_turn`, `max_tokens`, `stop_sequence`, `tool_use`, `pause_turn` (server tools), `refusal`, `model_context_window_exceeded`; an example Message with `stop_details` | [Handling stop reasons](https://platform.claude.com/docs/en/build-with-claude/handling-stop-reasons) | finish reasons |
| Thinking: on by default in the Messages API where supported; blocks `{"type": "thinking", "thinking", "signature"}` and `{"type": "redacted_thinking", "data"}`; `display` `summarized`, `omitted` (empty `thinking`, the default on current models) or `updates` (beta); within a tool-use turn thinking blocks **must** be passed back complete and unmodified, across turns recommended; within the latest assistant message the blocks may not be rearranged, edited or partly dropped; from the 5.1 models a block is valid only while everything before it is unchanged (append-only history) | [Thinking](https://platform.claude.com/docs/en/build-with-claude/thinking) | the envelope keeps the whole content array |
| Two-turn tool round trip with thinking: the assistant `content` echoed back exactly as received, thinking block included, then a user message with the `tool_result`; example request, response content and final answer | [Thinking in tool and multi-turn workflows](https://platform.claude.com/docs/en/build-with-claude/thinking-tool-workflows) | `thinking_tool_round_trip` fixture |
| Structured outputs: the schema in `output_config.format` with `type: "json_schema"` and `schema` (no name, no `strict` on the format); the JSON comes in a text block; `refusal` and `max_tokens` may break the schema; objects need `additionalProperties: false`; unsupported: recursive schemas, `minimum`/`maximum`, `minLength`/`maxLength`, most array constraints (read 2 Nov 2026, T2.7) | [Structured outputs](https://platform.claude.com/docs/en/build-with-claude/structured-outputs) | `OutputSpec`, `structured_output` fixture |
| **Not stated** on these pages: whether the key order inside a `tool_use` block's `input` matters when the turn is sent back; Delego sends objects with sorted keys. To check with the first recording | none | T2.5 open point |

## Responses API, read for the `openai-responses` adapter (2 Nov 2026, T2.6)

The per-event reference pages answer automated reads with HTTP 403 and the reference page is 2.2 million characters, so the examples come from the official OpenAPI specification, from which the reference is generated. The fixtures in `fixtures/providers/openai-responses/documentation/` are its examples.

| Topic | Source | Used for |
| --- | --- | --- |
| An example payload for every stream event: `response.created`, `response.in_progress`, `response.output_item.added` / `.done` (`output_index`, `item`), `response.content_part.added` / `.done`, `response.output_text.delta` / `.done` (`item_id`, `output_index`, `content_index`), `response.function_call_arguments.delta` / `.done`, `response.completed`, `response.incomplete` (`incomplete_details.reason`: `max_output_tokens`, `content_filter`, …), `response.failed` (`response.error`), `error` (`code`, `message`, `param`); every event has a `sequence_number`. Full examples: a streamed text response (with an SSE comment where deltas are omitted) and a whole response with a `function_call` output item | [openai/openai-openapi `openapi.yaml`](https://github.com/openai/openai-openapi/blob/c2aecc2fbe1ddff3e7500a0eaa5c2bc4c19c5318/openapi.yaml), commit `c2aecc2` (31 Oct 2026) | T2.6 decoder, fixtures |
| `ReasoningItem`: `id`, `summary`, `encrypted_content` "populated by default" for reasoning items returned by `POST /v1/responses`; when streaming, use the item of `response.output_item.done`, the one in `.added` may be incomplete, "especially important when `store` is `false`". `IncludeEnum` `reasoning.encrypted_content` enables stateless multi-turn use | same | replay of reasoning items |
| `FunctionTool`: `type`, `name`, `description`, `parameters`, **`strict` required**; `FunctionToolCall` output item: `id`, `call_id`, `name`, `arguments` (a JSON string), `status`; `FunctionCallOutputItemParam`: `type: function_call_output`, `call_id`, `output`; `EasyInputMessage`: `role`, `content` (string or parts), optional `type: message` | same | request building |
| `ResponseUsage`: `input_tokens`, `output_tokens`, `total_tokens` and their details; `ResponseErrorCode` (`server_error`, `rate_limit_exceeded`, `invalid_prompt`, `bio_policy`, …); HTTP errors as `ErrorResponse` `{"error": {"message", "type", "param", "code"}}` | same | usage, error mapping |
| `ResponseTextParam.format` = `TextResponseFormatJsonSchema`: `type: json_schema`, `name` (letters, digits, `_`, `-`, at most 64), `schema`, `strict` (default false), required `type`, `schema`, `name` (read 2 Nov 2026, T2.7) | same specification | `OutputSpec` for `openai-responses` |
| Streaming guide: the event union and the common events for text (`response.created`, `response.output_text.delta`, `response.completed`, `error`); no raw payloads | [Streaming API responses](https://developers.openai.com/api/docs/guides/streaming-responses) | T2.6 |
| Function calling guide: the follow-up request appends the response's output items to the input, then a `function_call_output` per call; reasoning items returned with tool calls must be passed back with the outputs; streamed calls: `output_item.added` (empty `arguments`), argument deltas, `.done`, `output_item.done` | [Function calling](https://developers.openai.com/api/docs/guides/function-calling) | round trip, fixtures |

## Agent Skills, read for skill packages (6 Nov 2026, T2.15)

| Topic | Source | Used for |
| --- | --- | --- |
| A skill is a folder with at least `SKILL.md`: YAML frontmatter, then Markdown instructions with no format restrictions; optional `scripts/` ("executable code"), `references/`, `assets/` and "any additional files or directories" | [Agent Skills — specification](https://agentskills.io/specification) | `delego_skills::package`, `skill` |
| Frontmatter: `name` required, 1–64 characters, "lowercase alphanumeric characters (`a-z`, `0-9`) and hyphens", not at either end, no `--`, "must match the parent directory name"; `description` required, 1–1024 characters; optional `license`; `compatibility` 1–500 characters; `metadata` "a map from string keys to string values"; `allowed-tools` "a space-separated string of tools that are pre-approved", "Experimental" | same | the frontmatter checks; `allowed-tools` recorded, never a grant (architecture.md §12) |
| Progressive disclosure: name and description at startup, the whole `SKILL.md` body when activated (under 5000 tokens recommended), resources only when required | same | §12 progressive loading |
| No YAML version or YAML subset is named; Delego accepts a strict subset of YAML that any YAML reader reads the same (`delego_skills::yaml`) | same (absence noted) | `delego.yaml` and frontmatter parsing |

## Model lists (checked 6 Nov 2026, `ctl provider models`)

| Topic | Source | Used for |
| --- | --- | --- |
| OpenAI-style list: `GET /models`, `{"object": "list", "data": [{"id", "object": "model", "created", "owned_by"}]}`, not paged | [OpenAI API reference — List models](https://developers.openai.com/api/reference/resources/models/methods/list) | `openai-chat`, `openai-responses` adapters |
| Messages list: `GET /v1/models`, `limit` 1–1000 (default 20), cursor `after_id`; answer `data` (each with `type: "model"`, `id`, `display_name`, …), `has_more`, `first_id`, `last_id`; `anthropic-version` header | [Claude API — List Models](https://platform.claude.com/docs/en/api/models/list) | `anthropic-messages` adapter |
| **Observed** (6 Nov 2026, Gemini's OpenAI-compatible endpoint): the list holds about 60 ids, each prefixed `models/` (text, image, audio, embedding and live models together); chat requests take the id without the prefix; `gemini-2.5-flash` answered HTTP 404 "no longer available to new users"; `gemini-3.7-flash` and `gemini-3.8-flash` answered 503 "Overloaded", `gemini-3.5-flash` answered | live, through `ctl provider models gemini` and `live_check` | the model chosen for W1 |
| **Observed** (7 Nov 2026, DeepSeek's Anthropic-compatible endpoint `https://api.deepseek.com/anthropic`, `x-api-key`): `GET /v1/models` answers 404 (the endpoint lists no models, as its guide's feature table suggests); a streamed Messages call with `deepseek-flash` answered and reported `deepseek-flash` | live, through `ctl provider models deepseek` and `ctl provider test` | the second family of W1 |

## GitHub Actions billing (checked 6 Nov 2026, T2.17)

| Topic | Source | Used for |
| --- | --- | --- |
| GitHub Free, private repositories: included usage "expressed as a monetary amount", $12 a month; Linux 2-core $0.006 a minute, Windows 2-core $0.010 (so about 1,200 Windows minutes); standard runners in public repositories "remain free"; without a payment method usage is blocked once the included amount is used; with one, it is paid unless a budget limits it | [GitHub Docs — GitHub Actions billing](https://docs.github.com/en/billing/concepts/product-billing/github-actions) | `.github/workflows/ci.yml` triggers; one push per task |

## To verify (added 1 Nov 2026 for v0.3.1, not yet read)

These facts were used in v0.3.1 from general knowledge. Read the source and move the row to the right section with its date before the task that depends on it.

| Topic | Where to check | Needed by |
| --- | --- | --- |
| cargo-deny per-crate licence exceptions and `[bans]` syntax | cargo-deny book | T0.2, ADR-029 |
| Licence of `webpki-roots` (only if bundled roots are ever needed; `option-ext` was settled in ADR-029 and `rustls-platform-verifier` in T2.0) | crates.io / repositories | ADR-029 |
| AppContainer process isolation without administrator rights | learn.microsoft.com — AppContainer isolation | ADR-028 |
| Windows Hello user-presence verification from a Win32 app (`UserConsentVerifier` and its interop interface) | learn.microsoft.com | ADR-012 |
| Windows 11 agent features (agent workspace, agent accounts, on-device MCP registry): status | Microsoft documentation and announcements | ADR-028 |
| Model identity fields of hosted providers (fingerprints or versions; Ollama's digest is checked, T2.0) | each provider's API reference | `model-gateway.md` §5.1, T2.9 |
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
