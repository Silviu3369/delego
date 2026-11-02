# M2 — Model gateway and W1

Status: **current milestone** (M1 gate passed on 1 November 2026; task list written from the v0.3.1 outline and what M1 taught us)
Objective: real models, any provider, and the read-only workload W1 (evidence report) driven through `ctl`, with no workload tied to one vendor (ADR-027). W1 must run end to end on at least two providers that speak **different protocol families**.

Gates to pass: Q13, Q18, Q19, Q20 (contract and manifest parts), plus W1 acceptance: an immutable report artifact with citations, a context manifest per model call, no side effect, on two protocol families (see `quality-gates.md`).

Rules for this milestone:

- Write the test for an invariant before the code that satisfies it (as in M1).
- This is the first milestone with network access. It is allowed only in `delego-models` and `delego-tools` (adapters, built-in tools), never elsewhere (architecture test and clippy ban, unchanged).
- Never install a local AI model or server: that is Silviu's call. When a task needs an endpoint or a key that does not exist yet, stop and ask; keys are stored only by Silviu, through `save-key.ps1`, in Windows Credential Manager.
- Provider facts come from the provider's current documentation or a recording, never from memory (`model-gateway.md` §13). Model names come from configuration.

---

## What M1 taught us (applied below)

1. **Tool ids are not wire names.** Delego tool ids contain dots (`fake.read`); most wire formats restrict function names (letters, digits, `_`, `-`). Adapters map ids to wire names reversibly, per request, and refuse a collision (T2.4). *Done in T2.4.*
2. **Inference is egress, and M1 did not check it.** The run engine records every model call as an operation allowed by class default, because there was no network. In M2 a model call is a policy decision with the workspace data policy and the locality of the address actually connected to (`security.md` §3 rule 4, §9; T2.10).
3. **Opaque provider state is stored in plain text in M1** (model receipts, with placeholders only). Real reasoning items and signatures must be encrypted at rest with a user- and machine-bound key (DPAPI, `delego-win`) before the first real provider runs (T2.1, T2.4). *Done in T2.1.*
4. **Environments differ.** Two CI failures came from the environment, not the code (the runner's user is the local administrator; a registry request reset). Identity checks compare canonical values; tests that use a network depend only on loopback fake servers; live checks are opt-in and never part of `cargo test`.
5. **Process-level tests must be looped.** Anything with real processes or sockets (fake servers, the gateway's timeouts) joins a suite that runs 20 times in a row before the gate, as `ci/recovery-suite.sh` does.
6. **The conversation is rebuilt from receipts.** The model receipt format (`delego-runtime/src/conversation.rs`) becomes a stored contract once real runs exist: version it before T2.4 lands, so later changes are migrations, not silent breaks. *Done in T2.1 (`v: 1`).*
7. **The approval subject is the approval screen.** W1 has no side effect, but egress approvals (a tainted run reading the web) must show the destination and the data that leaves; W2 adds the artifact hash (T2.12, T2.14).
8. **The schema subset is in-house.** Skill output schemas are Delego-authored and can stay inside it; provider-specific schema dialects for structured output are the adapter's job (`schema_dialect` in the profile). Widening it is decided only if a real case needs it.

---

## T2.0 — Re-verify the facts M2 builds on

- Every provider fact in `model-gateway.md` §2 and §2.1 against current documentation; record the date and source in `sources.md`.
- The HTTP stack candidates (`architecture.md` §20): reqwest with rustls, `ClientBuilder::no_proxy()`, a custom resolver hook, rustls-platform-verifier for the Windows certificate store. Exact versions, licences (`cargo deny`), and the APIs this plan relies on, checked on docs.rs. If ADR-029 needs another exception, stop and ask.

Done when: `sources.md` lists each fact with date and link; `dependencies.md` has a candidate row for each crate with the version to pin; nothing is added to `Cargo.toml` yet.

**Status (1 Nov 2026).** Done. `sources.md` has two new sections (providers re-checked for M2; the HTTP and TLS stack) and a section for the Windows facts verified by the T1.9 implementation; the rows they settle left "To verify". `model-gateway.md` §2 and §2.1 are updated, with four design consequences: unknown stream events are skipped but unknown content is `Unsupported`; streaming is a per-request capability (Qwen refuses tools with streaming); strict tool schemas are mapped per adapter; Gemini thought signatures are always echoed. Changes found: Ollama now has a stateless Responses endpoint and a cloud endpoint; LM Studio speaks all three families; DeepSeek renamed its models again and its Anthropic layer does not force tools with `any`; Qwen base URLs are per workspace and region; Google moved its thought-signature page and no longer documents the OpenAI-compatible fields (secondary sources report HTTP 400 without them). HTTP stack: reqwest 0.13.5, `no_proxy`, `dns_resolver`, `remote_addr` checked; its default rustls provider (aws-lc-rs) needs NASM on Windows, so ring is proposed for T2.2. Still unread: the Responses API event reference and hosted model-identity fields (T2.6, T2.9).

## T2.1 — Credentials (ADR-021 spike) and encrypted provider state

- Spike both backends behind `CredentialStore`: Windows Credential Manager (already used by the fixture recorder, target `delego/provider/<name>`) and a DPAPI-protected file. Compare: who can read it (same user only), what survives a backup and restore, how a user rotates or deletes a key, failure modes. Write the result into ADR-021 and **ask Silviu to decide**.
- Implement the chosen backend in `delego-win` (the only `unsafe`), resolved by Core and the worker; `ctl` and the pipe never carry a key (`security.md` §6, §8.1): `ctl provider add` takes a credential reference, never a value.
- DPAPI encryption for opaque provider state at rest (`architecture.md` §11.4, `model-gateway.md` §7): payloads holding `ProviderEnvelope`s are encrypted; the event's hash covers the ciphertext.

Done when: ADR-021 is decided; a test resolves a stored credential and proves the value is in no log, payload or database page; opaque state round-trips encrypted and fails to decrypt for another user (manual, once) or with a corrupted blob (automated).

**Status (1 Nov 2026).** Done. The spike compared both backends with code and tests (`crates/delego-win/src/credentials.rs`, `dpapi.rs`); results in ADR-021. **Decided by Silviu: Credential Manager.** Found on the way: a read during a credential's replacement can find it missing (up to ~40% of reads under back-to-back rewrites, never a torn value), so `delego_secrets::WindowsCredentials` retries "not found" briefly; and `save-key.ps1` used `cmdkey`, which put the key on a command line and stored it as roaming (`CRED_PERSIST_ENTERPRISE`). The script now writes through `CredWrite`, kept on this computer only, and has a self-test with a fake value (passed). The worker resolves credentials from Credential Manager. Model receipts have a version (`v: 1`, lesson 6) and the provider's opaque state is sealed in them: DPAPI in Delego builds (`apps/engine/src/sealer.rs`), a stand-in sealer in tests; a changed blob stops the run instead of continuing without it. Tests: credentials (round trip, local persistence, the size limit, concurrent reads during rotation), DPAPI (round trip, another purpose, 1 MiB, and every byte of a blob changed in turn: it never opens to other data; most changes are refused, but a change in the provider-id header field still opens to the original data, so "a changed blob fails" holds only for the data and signature), sealed receipts in the engine, and two end-to-end tests: the worker resolves a stored test key and the key appears in no file of the installation (database, WAL, logs; UTF-8 and UTF-16), and a missing key fails the call before it is made. Manual, once: a blob sealed by another Windows account does not open (`architecture.md` §11.4). The existing Gemini key still works; re-saving it with the new script would make it non-roaming.

## T2.2 — Egress foundation in `delego-models`

- One HTTP client builder for the whole crate: proxies disabled, HTTPS only (HTTP only to an explicitly configured loopback server), redirects re-checked on every hop, request and response size limits, connect, first-token and total timeouts.
- One shared resolver that applies the address rules of `security.md` §9 and §11 to every resolved address at connect time, and reports the address actually connected to; locality (local, LAN, remote) is computed from it, and a declared locality can only make it stricter.
- Tests against loopback fake servers only; DNS rebinding simulated with a resolver that answers differently at configuration and at connect time; a proxy set through environment variables is ignored.

Done when: the address table of `security.md` §9 is a table-driven test; the rebinding and proxy cases of Q19 pass at this level; the architecture test still finds no network client crate outside the network crates.

**Status (2 Nov 2026).** Done. `delego_models::egress`: `classify` (the address table, 31 rows including every range edge) and `HttpClient`: reqwest without default features and without proxies, rustls with ring (aws-lc-rs is not in the graph), a resolver that applies the rules to every address a name resolves to so a connection goes only to an address that passed, the same check for literal addresses, and the address actually connected to reported with its locality. HTTPS, or plain HTTP for a client that may reach only loopback; credentials in a URL refused; redirects only within the origin, three hops at most; request, response, first-byte, idle and total limits. Tests on loopback fake servers only: a name resolving to a refused address is never connected; `q19_dns_rebinding_between_configuration_and_connection_is_refused` (both directions); literal addresses; schemes; redirects; limits; `q19_proxies_from_the_environment_are_never_used` (a child process with every proxy variable set; the proxy gets no connection). Five mutations (proxies allowed, resolver unfiltered, literals unchecked, cross-origin redirects followed, unbounded responses) were each caught. Not yet tested: TLS end to end (the platform verifier against the Windows store), which comes with the first adapter that talks HTTPS (T2.4). Open for T2.14: `delego-tools` needs the same egress rules for its web tool and may not depend on `delego-models`; whether the client moves to a shared crate is decided then.

## T2.3 — SSE parser

- A small in-house parser for server-sent events (`model-gateway.md` §8): fields, multi-line data, comments, retries, a size limit per event and per stream; bytes split anywhere arrive as the same events.
- A fuzz target next to `frame_decoder`.

Done when: unit tests cover the specification's examples and every split point of the recorded fixtures; the fuzz target runs for a fixed time locally without a crash.

**Status (2 Nov 2026).** Done. `delego_models::sse::SseParser` follows the WHATWG rules (re-read for this task, `sources.md`), with three Delego choices: invalid UTF-8 is an error, each event and the stream have a size limit checked as bytes arrive, and `finish` reports a stream cut off in the middle of an event. Tests: the four examples of the specification, every line end (CR, LF, CRLF, including a CRLF split across reads), event types, ids carried over and ids with NULL ignored, comments, unknown and case-different field names, `retry`, one byte order mark (also split), invalid UTF-8, UTF-8 split inside a character, both limits, and splitting at every byte and one byte at a time. Every recorded stream in `fixtures/providers` gives the same events at every split point and ends cleanly; trimmed of its final blank line it is reported as cut off. Six mutations (CRLF as two line ends, the leading space kept, the byte order mark kept, an id with NULL accepted, the trailing LF kept, no event limit) were each caught. Fuzz target `sse_parser`: 467,503 inputs in 121 s without a crash or a split that changed the events; `frame_decoder`, set up in M0, ran too (281,480 inputs in 31 s). Fuzzing needs a nightly toolchain, now pinned (`nightly-2026-11-01`), and on Windows the ASan runtime on PATH (`AGENTS.md`).

## T2.4 — The `ProtocolAdapter` interface and `openai-chat`

- The interface of `model-gateway.md` §2.0: build a request from a `ModelRequest`, decode a stream into `StreamEvent`s, map errors to `ModelError` (§9), report model identity, list models where the endpoint can. Provider wire types stay inside the adapter module.
- The `openai-chat` adapter and its fake server (loopback, scripted from the recorded fixtures).
- Tool name mapping (lesson 1) and opaque state echo (thought signatures, `extra_content`; lesson 3).
- Golden tests: decoding each recorded fixture in `fixtures/providers/openai-chat/` produces the sequence the M1 scripted double mirrors (`delego-testkit` `scripts::recorded_*`), opaque payloads compared by position.
- Version the model receipt format (lesson 6).

Done when: golden tests pass on every recorded fixture; the fake server drives the run engine end to end with fake tools; the error fixtures (invalid key, 503) map to `Auth` and `Overloaded`.

**Status (2 Nov 2026).** Done. `delego_models::adapters`: the `ProtocolAdapter` interface (build a request with its tool names, a `ResponseDecoder` per response, `map_error`, the reported model; `adapter_for(family)` so code outside the crate never names a family), `render_data` for untrusted data, and `openai_chat`. `delego_models::gateway::HttpGateway` runs one adapter over the egress client: the credential is resolved right before the request and goes only into its header (a missing one fails before anything is sent); the answer is decoded as what arrived, so a provider that answers a streamed request whole is decoded and reported (`streamed: false`) instead of yielding nothing, which a test found. Two errors were added to §9: `Unreachable` (no response; retried, bounded) and `Refused` (egress rules; never retried). `delego_models::fake_provider` (`dev-fakes` only) is a loopback HTTP server that replays recorded responses and keeps the requests it got. Tests: golden tests rebuild every recorded request exactly (the round trip's assistant turn from the adapter's own decoding, so the thought signatures go back in their place) and decode every recorded response to the expected events (streams to the testkit `recorded_*` sequences, opaque state by position); `invalid_key` maps to `Auth` and the 503 to `Overloaded`; the same recordings replayed over HTTP through the gateway; a recorded tool round trip drives the run engine to success with a fake tool, the opaque state surviving the sealed receipt and the key absent from the database (`crates/delego-runtime/tests/engine.rs`); TLS end to end: a loopback server with a self-signed certificate is refused during the handshake, before any request byte (`crates/delego-models/tests/tls.rs`). Eleven mutations (opaque echo dropped, names not mapped back, `Finished` too early, auth by status only, unknown content ignored, a cut stream completed, text dropped, empty content sent, fragments matched by id, certificate checks off) were each caught. The socket tests (egress, gateway, TLS, the engine over HTTP) form `ci/network-suite.sh` (lesson 5), which passed 20 consecutive runs. Live, once (`examples/live_check.rs`, opt-in, key from Credential Manager): a streamed call to the recorded provider over HTTPS answered `pong` with its opaque state and model identity, verified against the Windows certificate store. Not done here: structured output is not part of `ModelRequest` yet (its response is golden-tested; the request comes with the contract suite, T2.7); model listing moves to `ctl provider` (T2.8) with a recorded `/models`; whether the provider honours `stream_options.include_usage` is still open (the two live attempts timed out at 120 s and then the provider answered 503 "high demand" to every call), so usage in streams stays off by default; the engine does not record the reported model or the connected address yet (T2.9, T2.10).

## T2.5 — `anthropic-messages` adapter

- Adapter, fake server, golden tests. Thinking blocks that must be sent back are kept in the segment's envelope (§7).
- Fixtures need a real endpoint speaking this format. **Ask Silviu** which one (hosted, or a local server he installs himself); record with the existing recorder and his stored key.

Done when: as T2.4, for this family; if no endpoint is available yet, golden tests run on fixtures written from the official documentation and are marked as such until a recording replaces them.

**Status (2 Nov 2026).** Done, on documentation fixtures. **Decided by Silviu:** no endpoint for now; fixtures from the official documentation, marked as such, until a recording replaces them. Read for it (`sources.md`): streaming, errors, handling tool calls, stop reasons, thinking, and the two-turn thinking and tool-use walkthrough. `fixtures/providers/anthropic-messages/documentation/` has nine scenarios (text, tool use and thinking streamed; a tool round trip and a thinking-and-tool round trip, whole; an error event inside a stream; HTTP 529, 401 and 404); each `meta.json` names its pages and what was changed (no `tool_choice` or `thinking` in the requests, because Delego sends neither) or added (`stop_reason` and `model` where a page shows only `content`). The adapter (`delego_models::adapters::anthropic_messages`): the documentation requires every assistant turn to go back **exactly as received**, thinking and redacted-thinking blocks unchanged and in their place, so the whole content array of an answer is kept in one envelope (sealed in the receipt) and sent back verbatim after checking that it still has the turn's text and tool calls; thinking never becomes text; consecutive user messages merge, tool results first; `ping` and unknown events are skipped, unknown block or delta types are `Unsupported`, an `error` event is an error; cumulative usage, no total reported (the engine adds input and output); errors by documented type, then by status (`billing_error` counts as `Auth`: no retry helps). The gateway gained `x-api-key` authentication and adapter headers (`anthropic-version`). Tests: golden (every documented request rebuilt exactly, round trips from the adapter's own decoding; every response to its events; a streamed thinking block kept whole with its signature; cut streams `Incomplete`); every fixture of both families replayed through the gateway over HTTP with the right key header; the run engine completes the tool round trip of each family, and the thinking round trip, over HTTP with a fake tool, all opaque state coming back through the ledger. Nine mutations (thinking dropped on the way back, the check of the content sent back, tool results after text, the first usage count kept, overload not retryable, signature lost, thinking shown as text, empty tool input, unknown events failing) were each caught. Not verified, until a recording: whether the key order of a tool's `input` matters when a turn is sent back (Delego sends JSON objects with sorted keys); how real endpoints differ from the documentation (§2.1 lists gaps of the compatible servers).

## T2.6 — `openai-responses` adapter

- Adapter, fake server, golden tests; `store: false` and replay of reasoning items, including encrypted content (§7).
- Fixtures: as T2.5, ask Silviu for the endpoint.

Done when: as T2.5.

**Status (2 Nov 2026).** Done, on documentation fixtures. **Decided by Silviu:** as for T2.5, fixtures from the official documentation until a recording replaces them. The per-event reference pages refuse automated reads (HTTP 403) and the reference page is 2.2 million characters, so the examples come from the official OpenAPI specification (`openai/openai-openapi`, commit `c2aecc2`, 31 Oct 2026), which has an example for every event; the streaming and function-calling guides were read too (`sources.md`). `fixtures/providers/openai-responses/documentation/` has nine scenarios: the specification's streamed text and function-call examples verbatim (requests with `store: false`, `max_output_tokens` and `strict: false` added), a stateless round trip with a reasoning item, a streamed function call, `response.incomplete`, `response.failed`, an `error` event, HTTP 401 and 500; composed parts are named in each `meta.json`. The adapter (`delego_models::adapters::openai_responses`): always `store: false`; the output items of an answer (reasoning with its `encrypted_content`, function calls, messages) are kept in one envelope and replayed unchanged in the next `input`, after checking that they still have the turn's text and tool calls; tool results are `function_call_output` items; function tools carry `strict: false` (Delego schemas may have optional members); when streaming, the item of `response.output_item.done` is authoritative, as the specification says for reasoning, and text or arguments it has beyond the deltas are emitted then (the specification's own example omits deltas); a refusal is `ContentFiltered`; `response.failed` and `error` events map by their documented codes; HTTP errors share the `openai-chat` mapping (same body). Tests: golden (every documented request rebuilt exactly, every response decoded, cut streams `Incomplete`); every fixture of the three families replayed through the gateway over HTTP; the run engine completes four round trips over HTTP with a fake tool (one per family, and the thinking one), all opaque state coming back through the ledger. Eight mutations (state stored on the provider, reasoning dropped on replay, strict tools, the replay check, a whole failed response taken as an answer, which a new test then caught, tool calls finishing as `Stop`, truncation as `Stop`) were each caught. Not verified, until a recording: how real servers (Ollama's stateless Responses, LM Studio) differ; whether a reasoning item is accepted back with fields such as `status` that the specification marks as populated by the API.

## T2.7 — Provider contract suite (Q13)

- `tests/contract/`: the same scenarios (text, stream, tool call, tool round trip, structured output, each error class, an unsupported option) against the fake server of every family; unsupported options fail explicitly, never silently dropped.
- The W1 contract scenario of Q20 runs here on every family.

Done when: Q13 passes on Windows CI, and the contract suite passes 20 consecutive local runs.

**Status (2 Nov 2026).** Done, except the W1 scenario. `tests/contract/` (a test target of `delego-models`): eight `q13_` tests, each run against every family of `delego_models::adapters::FAMILIES` through the real gateway and adapters over loopback HTTP; the file names no family (ADR-027). A family-neutral `Script` (text, a tool call, an error class, a stream that breaks off) is written in each family's wire format by `delego_models::fake_scripts::render` (`dev-fakes`), shaped like that family's fixtures. Scenarios: text and tool calls, whole and streamed (tool ids never on the wire, mapped back); a tool round trip sending back the call, every piece of provider state and the result; structured output (requested and returned, a bad format name refused before sending); every error class mapping the same way (auth, rate limit with `retry-after`, overload, timeout, context too long, invalid request); failures before a response (unreachable, refused by the egress rules, missing key); a stream that breaks off is `Incomplete`; an option a family does not support (its own or another family's) is `Unsupported` before anything is sent. To make that possible `ModelRequest` gained `output` (text, or JSON with a schema, mapped to each family's documented field: `response_format`, `output_config.format`, `text.format`) and `options` (`<family>.<option>`; no adapter supports any option yet, so every one is refused by name until profiles bring them, T2.9). The recorded structured-output request is now rebuilt exactly too, and the documentation's structured-output example joined the `anthropic-messages` fixtures. Found by the suite: with a bad format name two families refused the request and the third sent it; the name is now checked by all three. Mutations of one family at a time (options ignored, tool ids sent, timeout taken for overload) were caught by the suite; a structured-output field renamed was caught by the golden tests, since the suite only checks that the schema was sent. The suite joined `ci/network-suite.sh`, which passed 20 consecutive runs. **Moved:** the W1 contract scenario of Q20 needs W1, which T2.14 builds; it is added to this suite there.

## T2.8 — Provider configuration and `ctl provider`

- Migration: `providers` and `model_profiles` (`architecture.md` §9, `model-gateway.md` §4). Providers are user configuration in the database; `config/providers.example.toml` documents the shape.
- Protocol and `ctl`: `provider add|list|test`, `model enable` (model ids only from the user or a listing, never guessed). No silent fallback to another provider or model.
- Runs pin provider, model, protocol, adapter version and profile version (§8.2); the worker replaces the M1 `WorkerModel` with the pinned provider.

Done when: a provider is added, tested (one echo call), enabled and pinned by a run, all through `ctl`; a run whose pinned provider is disabled waits with PROVIDER_UNAVAILABLE instead of switching.

**Status (2 Nov 2026).** Done. Migration `0003_providers.sql` (`providers`, `model_profiles`) and `delego-ledger` functions for them, each change an event on the workspace stream (tests first: an id taken once, the endpoint never changing, a key reference exactly when the provider authenticates, repeats changing nothing, no column able to hold a key). Ten protocol kinds (`provider.add/added`, `provider.list/listing`, `provider.set_enabled/updated`, `provider.test/tested`, `model.enable/enabled`; schemas regenerated) and the `ctl` commands. Core checks what is added: a known protocol family, an endpoint the egress rules accept (plain HTTP only to loopback, a declared locality only narrowing), and a credential reference only in Delego's namespace `delego/provider/<name>` (`security.md` §8.1). `provider test` makes one short call through the gateway with the key from Credential Manager, reading the database before the call and holding nothing open during it. Runs pin provider, model, protocol, adapter version (every adapter now has one) and profile version; a task naming a disabled provider or a model not enabled is refused. The engine asks the gateway before every model call whether its model is available; the worker's model for a pinned run is unavailable when the provider or model is disabled or no longer has the pinned versions, and the run then waits with `PROVIDER_UNAVAILABLE` before any model operation exists; enabling a provider queues such runs again. Tests: ledger (6), protocol round trips, the engine (an unavailable provider makes the run wait, the model is not called, the run continues when it is back), unit tests for ids, credential names, gateways and egress rules, and two end-to-end tests with real processes and a fake provider on loopback: add, test, enable and pin through `ctl` with the run succeeding; a run whose pinned provider is disabled while it waits for an approval waits with `PROVIDER_UNAVAILABLE` after the approval, a second enabled provider gets nothing, a new task naming the disabled provider is refused, and enabling it requeues the run, which succeeds. They joined `ci/network-suite.sh` (20 consecutive runs passed). Live, once: the recorded provider added through `ctl` with its stored key; `provider test` reached it over HTTPS and reported the 503 "high demand" it has answered all day as `Overloaded`, with exit code 1. Not done here: model listing (with profiles, T2.9); `ModelError::Auth` still fails a run instead of waiting with `PROVIDER_UNAVAILABLE` as §9 says (T2.9 or T2.10 decide); provider `headers`, `options` and `timeouts`.

## T2.9 — Capability profiles and qualification (Q18)

- Profiles per `(provider, model, protocol, adapter_version)` with model identity (§5.1); a changed identity drops every capability to UNTESTED.
- `tests/conformance/`: the qualification scenarios of §5.2, opt-in live runs with the user's key, N = 30 for tool calling, forced tool choice and structured output, pass counts in a stored report.
- Assignment rule (§5.3): Core refuses a model whose profile does not satisfy a skill's required capabilities, with the reason.

Done when: Q18 passes against fake servers; one live qualification report exists for each provider used by W1, with its pass counts and model identity.

**Status (2 Nov 2026).** Done except the live report. `delego_models::qualification`: seven scenarios with checks in code, levels from pass counts (NATIVE only at the full number of runs; SMOKE labelled and satisfying nothing), provider trouble retried and never counted, a report with pass counts, failure reasons and the model identity. `tests/conformance/` (5 tests) runs them against the fake server of every family: a perfect model qualifies NATIVE; prose instead of a tool call or a schema does not; invented or injected tools fail; trouble is retried. Core: `model.qualify` (`ctl model qualify`) runs them live with the provider's key and stores the report as the profile's capabilities and a `model.qualified` event, raising the profile version; `config.requires` is checked at submit (§5.3). The worker drops a qualified profile to UNTESTED when the model answers under another identity, and checks the pin before every model call; a test found it checked only once per pass, so a change mid-pass went unnoticed. Tests: ledger (qualification and identity change), the gate test `q18_an_unqualified_or_failing_model_is_refused_and_a_qualified_one_accepted` through `ctl` with real processes (unqualified: refused with `UNTESTED (not qualified)` and the command to qualify; failing: refused with `PARTIAL` and `10 of 40`; qualified: accepted, pinned at profile version 2, succeeds), and an identity change making a running run wait. **Open:** the live report for each provider W1 uses (W1's providers are chosen in T2.16); the recorded provider has answered 503 "high demand" all day.

## T2.10 — Data policy and inference as egress (Q19)

- Workspace data policy (`security.md` §9): data class → allowed localities, stored per workspace.
- Before every model call, policy decides on the call as egress: the highest data class in the context, the provider's locality from the connected address, the run's taint. Refused before any byte leaves; the decision is recorded like any other (lesson 2).

Done when: every Q19 case passes (confidential-local workspace and a remote provider; a provider declared local resolving to a public address; rebinding between configuration and connect; an environment proxy), with an event recorded for each refusal.

**Status (2 Nov 2026).** Done. `delego-policy`: `DataPolicy` (the defaults of `security.md` §9; secret data can be allowed nowhere) and `decide_inference(policy, data class, endpoint localities, declared locality)`, tested first and mutation-checked (four mutations caught). Migration `0004_data_policies.sql` and ledger functions (the stored policy or the defaults; `data_policy.set` events). Before every model call the engine records the decision as a run event (`model.egress_allowed` or `model.egress_refused`, with data class, localities, provider and taint) and stops the run on a refusal before any operation exists; the worker builds the call's client with exactly the localities left, so the address actually connected to is checked at connect time. Found while testing: a declared locality must be strict both ways (a loopback tunnel declared `REMOTE` gets no confidential data; a provider declared local resolving to a public address is refused), which is stricter than `security.md` §9 said; §9 is updated. Gate tests through `ctl`: `q19_a_confidential_run_never_reaches_a_remote_provider` (refused at connect, refused before any operation when declared remote, secret data to no model, confidential data to the local provider allowed) and `q19_a_provider_declared_local_that_is_not_is_treated_as_remote`; rebinding and proxies stay tested at the client (T2.2). Not done: editing a workspace's policy through `ctl`.

## T2.11 — Context builder

- `delego-context`: the slots of `architecture.md` §5.7 in order, each with a token budget; untrusted content fenced and labelled as data; every item with id, version or hash, provenance, taint and data class.
- The context manifest of §13.3 replaces the M1 stub event `context.built`.

Done when: unit tests cover slot order, budgets and truncation decisions; every model call of the engine tests writes a manifest naming each included item.

**Status (2 Nov 2026).** Done. `delego-context`: the slots of `architecture.md` §5.7 in order, items with id, version (a SHA-256 prefix when nothing better exists), provenance, taint and data class; per-slot and total token budgets (estimated); required items never dropped (the build fails with the slot, the tokens and the budget), optional ones dropped from the last slot backwards with the reason in the manifest; the highest data class and the taint of what was included. Six unit tests (slot order and order within a slot, a slot budget, the total budget, required items failing the build, data class and taint, versions and estimates). The engine builds every model call from it, before the model operation exists, and records `context.manifest` in place of the M1 stub `context.built`; a context that does not fit fails the run with `context_too_long` and records why. The requests themselves are unchanged (the fixture round trips over HTTP still pass), because the providers that check thinking blocks refuse a changed prefix: no slot holds text that varies between calls, and the history keeps its order. Test: every model call of a run writes a manifest naming each item the request carried, with tool versions from the registry and model turns and tool results marked tainted. Not done: compaction (shortening the history), and the slots whose sources arrive later (skills T2.15, evidence T2.13, memory).

## T2.12 — Artifact store and sources

- `staging → hash → validate → atomic rename → database row` (§11.3); orphans reconciled at start-up; path rules of §11.2 (no `..`, absolute paths, alternate data streams, device names, reparse points).
- Source ingestion for workspace documents: content-addressed, with origin, version and taint.
- Artifact hashes become part of approval subjects where an action references artifacts (lesson 7).

Done when: crash tests at each step of the artifact pipeline leave no reference to incomplete bytes; the path rules are a table-driven test.

## T2.13 — Retrieval

- Scoped FTS5 search (§13.4): authorisation before search and again before materialisation; forbidden data excluded before retrieval; bounded passages packed within a token budget.

Done when: tests show a document outside the run's scope is never returned, even when it matches best; passages respect the budget.

## T2.14 — Built-in tools for W1

- Read tools through the dispatcher, each with a descriptor and schema inside the subset: workspace search (R1, local), source read (R1, local), one external information source (R1 with egress, destination checked by the egress rules; a tainted run needs authority, as policy rule 9 already says), and `artifact.write` (R2, creates a Delego-managed artifact).
- Which external source W1 uses (a fetch of a user-given URL, or a file the user adds) is **Silviu's choice**; ask before implementing it.

Done when: each tool has dispatcher tests like the fake tools in M1, including size and time limits and refused destinations.

## T2.15 — Skills and `evidence-report`

- Skill packages (`architecture.md` §12): `SKILL.md`, `delego.yaml` validated (capabilities only; a manifest naming a provider or model id is rejected: Q20 manifest part), schemas, evals; pinned by digest; lifecycle imported → validated → enabled.
- The first-party skill `evidence-report`: procedure, output schema (report with citations), evals with negative cases.

Done when: the Q20 manifest check passes; the skill's evals run against the scripted model.

## T2.16 — W1 end to end

- W1 through `ctl` on two providers of different protocol families, chosen with Silviu from what he has keys or local servers for. A local endpoint, if he provides one, passes the contract suite and gets an honest qualification report; W1 runs on it only if it qualifies for tool calling.
- Acceptance checked by code: an immutable report artifact with citations that resolve to the sources used, a context manifest per model call, no side effect (no operation above R2).

Done when: both W1 runs succeed and their run bundles verify; the reports are linked from the M2 status below.

## T2.17 — Gate tests and review walkthrough

- Gate tests named after their ids (`q13_*`, `q18_*`, `q19_*`, `q20_*`) in `tests/contract/`, `tests/security/` and `tests/architecture/`; contract and egress suites looped 20 times (lesson 5).
- `docs/review/M2-gateway-and-egress.md`: a plain-language walkthrough of the adapter interface, the egress rules and inference-as-egress policy, linked to code and tests, as for M1.

Done when: the gates pass on Windows CI and the walkthrough is written.

---

## M2 exit gate

- [ ] ADR-021 decided and implemented
- [ ] Q13, Q18, Q19, Q20 pass on Windows CI
- [ ] Contract and egress suites pass 20 consecutive local runs
- [ ] W1 succeeds end to end through `ctl` on two providers of different protocol families
- [ ] No network access outside `delego-models` and `delego-tools` (architecture test and clippy socket ban)
- [ ] `docs/review/M2-gateway-and-egress.md` written, and Silviu confirms he can follow it

Then the M3 task list is written, using what M2 taught us.
