# Delego — Model Gateway and Providers

Version: 0.3.1 · 1 November 2026 · Companion to `architecture.md`

Goal: the user can run Delego with **any** model: Claude, OpenAI, DeepSeek, Qwen, any OpenAI-compatible service, or a local model served by Ollama, LM Studio or a llama.cpp-style server. Nothing in the platform depends on one vendor, and the platform knows honestly what each model can and cannot do.

---

## 1. Principles

1. **Delego owns the message model.** Provider request and response types exist only inside adapter modules. Run state, tools, approvals, memory and persistence never contain provider types.
2. **Adapt to wire protocols, not to vendors.** Most providers speak one of a few protocols. Delego implements protocols once and configures providers as instances.
3. **No lowest common denominator.** Shared capabilities use the shared interface; provider-specific options are namespaced, validated and explicit.
4. **Capabilities are measured, not assumed.** A model is assigned to a workflow only after it passes the qualification checks that workflow needs.
5. **Unsupported means fail.** A requested capability the model lacks is an explicit error, never silently dropped.
6. **No silent fallback.** Delego never switches provider or model on its own. Switching is a user decision and starts a new continuation segment.
7. **Inference is egress.** Every call is checked against the workspace data policy (`security.md` §9).
8. **No vendor is special (ADR-027).** No vendor SDK, no vendor name outside this crate, no workload that needs one vendor. A vendor-only feature is an optional capability with a neutral path or an explicit `Unsupported`. Delego must work with any single provider configured, including only a local one.

---

## 2. Protocol families

| Family id | Wire format | Covers (as documented; re-checked 1 Nov 2026, T2.0) |
| --- | --- | --- |
| `anthropic-messages` | Anthropic Messages API (`/v1/messages`) | Anthropic; DeepSeek's Anthropic-compatible endpoint; Ollama's and LM Studio's Anthropic-compatible endpoints |
| `openai-responses` | OpenAI Responses API (`/v1/responses`) | OpenAI (recommended by OpenAI for new projects); Ollama (since v0.13.3, stateless only) and LM Studio |
| `openai-chat` | OpenAI Chat Completions (`/v1/chat/completions`) | DeepSeek, Qwen via Alibaba Cloud Model Studio, Gemini (beta compatibility layer), Ollama, LM Studio, llama.cpp-style servers, most hosted OpenAI-compatible services |

Why all three in M2:

- **Native OpenAI needs Responses for agentic work.** OpenAI's migration guide states that Chat Completions remains supported, that starting with GPT-5.4 Chat Completions does not support tool calling with `reasoning_effort` other than `none`, and that GPT-6 Astra and GPT-6.1 Sol require the Responses API for tool calling.
- **Almost everything else speaks Chat Completions.** One `openai-chat` adapter covers DeepSeek, Qwen, local servers and many hosted services.
- **Anthropic speaks Messages.** And several other providers accept that format too.

Adding a provider that speaks one of these formats is configuration, not code. A provider with its own format (for example a future native Gemini adapter) is a new adapter module behind the same interface.

### 2.0 The adapter interface

Every protocol family implements one `ProtocolAdapter` interface inside `delego-models` (indicative: build a request from a `ModelRequest`, decode a stream into `StreamEvent`s, map errors to `ModelError`, report the model identity, list models if the endpoint can). The rest of Delego sees only this interface, the Delego message model (§3) and capability profiles (§5). Adding, replacing or removing a family touches only this crate, its fake server, its fixtures and this document. Family ids such as `anthropic-messages` name wire formats, not vendors.

As built (T2.4, `delego_models::adapters`):

- `build_request(model, request, options)` returns the path, the JSON body, whether it streams, and the request's **tool names**: Delego ids (`fake.read`) are mapped to wire names (letters, digits, `_`, `-`, at most 64) and back, per request; two ids that would share a wire name are refused. `AdapterOptions` says whether to stream, whether the provider accepts tools with streaming, and whether to ask for usage in a stream (off until a recording shows it honoured).
- `decoder(request)` returns a `ResponseDecoder`: `feed(bytes)` returns the events those bytes complete, `finish()` the last ones, `reported_model()` the identity the provider gave (compared, never trusted, §5). `Finished` is emitted at the end of the response, after any usage; a response without a finish reason, or cut off inside an event, has none and assembles as `Incomplete`.
- `map_error(status, headers, body)` maps a failed response (§9).
- Untrusted `Data` is rendered by `render_data`, the same in every family: a one-line label and a fence longer than any run of backticks in the text, so the text cannot close it.
- Model listing arrives with `ctl provider` (T2.8), from a recorded `/models` response.

`anthropic-messages` (T2.5, from the documentation) keeps the whole content array of an answer in one envelope `{"family": "anthropic-messages", "content": [...]}`, because the documentation requires each assistant turn to be sent back exactly as received, thinking and redacted-thinking blocks unchanged and in their place among the text and tool-use blocks. On the way back the array is checked against the turn's text and tool calls (same text, same calls with the same ids, names and arguments, in order) and then sent unchanged; a turn without an envelope is built from its text and tool calls. Thinking text never becomes answer text. Tool results go first in their user message; consecutive user messages are merged. The gateway sends the key as `x-api-key` when the provider is configured so (§4) and the adapter adds `anthropic-version: 2023-06-01`.

`openai-responses` (T2.6, from the specification) is always stateless (`store: false`) and keeps the output items of an answer in one envelope `{"family": "openai-responses", "output": [...]}`: reasoning items with their `encrypted_content`, function calls and messages, replayed unchanged in the next request's `input` after the same check against the turn's text and tool calls. When streaming, the item of `response.output_item.done` is authoritative (the specification says so for reasoning; its own streaming example omits deltas), so text or arguments it has beyond the deltas are emitted then. Function tools carry `strict: false`.

`openai-chat` keeps opaque state in envelopes `{"family": "openai-chat", "extra_content": …}`, with `"tool_call_id"` when it came on a tool call, and sends each back in the place it came from; an envelope of another family is refused (state never crosses segments, §7). Content members it does not know (`reasoning_content`, a second choice, an unknown finish reason) are `Unsupported`; members sent empty (`null`, `[]`) are ignored.

### 2.1 Compatibility notes (31 October 2026, re-checked 1 November 2026 for M2)

These come from each project's documentation and are recorded so the adapters can handle known gaps. Sources and dates: `sources.md`. Re-verify before implementing an adapter; providers change.

| Endpoint | Documented gaps relevant to Delego |
| --- | --- |
| Ollama, OpenAI-compatible (`http://localhost:11434/v1`; cloud `https://ollama.com/v1`) | `tool_choice`, `logit_bias`, `user`, `n`, logprobs not supported; images as base64 only; `/v1/responses` exists (stateless only) |
| Ollama, Anthropic-compatible (base `http://localhost:11434`; cloud `https://ollama.com` needs `Authorization: Bearer`) | `count_tokens`, `tool_choice`, `metadata`, prompt caching, batches, citations, PDF blocks not supported; thinking `budget_tokens` accepted but not enforced; token counts approximate; streamed errors may come as an HTTP status instead of an `error` event (the page says both) |
| LM Studio (`http://localhost:1234/v1`) | Speaks all three families (Chat Completions, Responses, Anthropic Messages). Structured output depends on the model: "Not all models are capable of structured output, particularly LLMs below 7B parameters" |
| DeepSeek, Anthropic-compatible (`https://api.deepseek.com/anthropic`) | Ignored: `top_k`, `thinking.budget_tokens`, `cache_control`, `disable_parallel_tool_use`. `tool_choice` `any` does **not** force a call (treated as `auto`); `tool` returns 400 in thinking mode. `document`, `search_result`, `redacted_thinking` blocks unsupported |
| DeepSeek, OpenAI-compatible (`https://api.deepseek.com`) | Model names keep changing (now `deepseek-flash`, `deepseek-v4-pro`; older names accepted but routed to other models); never hard-code them, and treat the model identity as `UNVERIFIABLE` |
| Qwen via Model Studio | Per-workspace, per-region base URLs (`https://{WorkspaceId}.<region>.maas.aliyuncs.com/compatible-mode/v1`); a key works only in its region (401 otherwise); **tools cannot be combined with streaming**; tools must be sent on the result turn too; only the first message may be `system` |
| Gemini via Google AI Studio, OpenAI-compatible (`https://generativelanguage.googleapis.com/v1beta/openai`), checked 1 Nov 2026 | Chat Completions (with streaming, tools, `tool_choice`) and `/models`; no Responses or Messages endpoint is documented. Gemini 3 supports **thought signatures** in Chat Completions: opaque state attached to the assistant message, likely required back on the next turn (`reasoning_state` = OPAQUE_REPLAY_REQUIRED); the dedicated thought-signatures page has not been read yet, and the `tool_round_trip` recording will show it. `reasoning_effort` maps to Gemini thinking levels and cannot be combined with `thinking_level`/`thinking_budget` in `extra_body`. The compatibility layer **silently ignores** parameters it does not support (documented for image generation), which contradicts "unsupported means fail" (§1): qualification must check every capability instead of trusting that a request was honoured. Beta; Google recommends its native API, which would be a fourth protocol family |
| Gemini, **observed in recordings** (`fixtures/providers/openai-chat/gemini/`, `gemini-3.8-flash`, 1 Nov 2026) | (1) Error bodies are a JSON **array**, `[{"error":{"code","message","status"}}]`, not the usual object. (2) An invalid key returns **HTTP 400** `INVALID_ARGUMENT` ("Please pass a valid API key"), not 401: `ModelError::Auth` must come from the body, not the status. (3) HTTP 503 `UNAVAILABLE` ("high demand") happens on the free tier; it is retryable (`Overloaded`). (4) A `thought_signature` comes with **every** assistant message, plain text included: in `message.extra_content.google`, inside each `tool_calls[i].extra_content.google`, and in streams on the final delta. Sending the assistant message back verbatim was accepted (`tool_round_trip`); whether omitting it fails was not tested. (5) Streamed tool calls arrive **whole in one chunk**, and the stream ends with `finish_reason: "stop"`, while the non-streamed call says `"tool_calls"`: tool calls are detected from the content, never from `finish_reason`. (6) `total_tokens` includes hidden thinking tokens that `completion_tokens` does not (pong: 1 completion, 125 total); streams carry no `usage` unless asked for (not tried). (7) `response_format` `json_schema` with `strict` was honoured in the one structured run (qualification needs 30) |

Consequences of the M2 re-check (T2.0):

- **Unknown stream events are skipped, unknown content is not.** Anthropic's versioning policy says new event types may appear and must be handled gracefully, so decoders skip and count unknown event types. A content block or delta of an unknown type is `Unsupported`, never dropped: dropping it would silently lose part of the answer.
- **Streaming is a per-request capability.** Qwen refuses tools with streaming; the adapter sends such requests unstreamed, and the profile records `streaming` with tools separately.
- **Strict tool schemas differ.** OpenAI's strict mode needs every property in `required` and `additionalProperties: false` everywhere. Delego schemas already forbid unnamed members; optional members are mapped to required-but-nullable for strict mode, or the call goes non-strict, decided per adapter and recorded in `schema_dialect`.
- **Thought signatures are echoed always.** Google's own pages no longer show the OpenAI-compatible fields; secondary sources report HTTP 400 without them on Gemini 3. The adapter sends every `extra_content` back unchanged, and a recording without it decides whether omitting it fails.

Consequence for the design: `tool_choice` cannot be relied on everywhere. Workflows that need "force this tool" must check the capability `forced_tool_choice` and otherwise use a workflow step that validates the model's output instead.

---

## 3. Delego message model

```rust
// Indicative shape — the real types live in delego-models::message.
pub struct ModelRequest {
    pub segment_id: SegmentId,          // continuation segment, see §7
    pub system: Vec<ContentPart>,       // platform + workspace + agent + skill rules
    pub messages: Vec<Message>,         // user, assistant, tool_result
    pub tools: Vec<ToolSpec>,           // name, description (the tool descriptor's own, M5 T5.18), JSON Schema, side-effect class (not sent)
    pub tool_choice: ToolChoice,        // Auto | None | Required | Specific(name)
    pub output: OutputSpec,             // Text | JsonSchema { schema, strict }
    pub limits: CallLimits,             // max_output_tokens, timeout
    pub options: ProviderOptions,       // namespaced, validated, e.g. "openai.reasoning_effort"
}

pub enum ContentPart { Text(String), Image { media_type: String, bytes_ref: BlobRef }, Data { label: String, taint: Taint, text: String } }

pub enum StreamEvent {
    TextDelta(String),
    ToolCallStart { call_id: String, name: String },
    ToolCallArgsDelta { call_id: String, json_fragment: String },
    ToolCallEnd { call_id: String },
    OpaqueState(ProviderEnvelope),      // reasoning items etc., kept but never shown as audit
    Usage(Usage),
    Finished(FinishReason),
    Error(ModelError),
}
```

As built (T2.7): `ModelRequest` has `system`, `messages`, `tools`, `max_output_tokens`, `output` (`Text`, or `JsonSchema { name, schema, strict }`) and `options` (`<family>.<option>`, refused by name by every adapter until capability profiles bring supported options, T2.9). Tool choice, limits other than the output tokens, and images are not in it yet.

Rules:

- Tool call arguments are assembled from fragments, then validated against the tool's JSON Schema in the dispatcher. Invalid JSON is a typed error, never "best effort" execution.
- The side-effect class of a tool is never sent to the model and never decided by it.
- Untrusted content is passed as `ContentPart::Data` and rendered by every adapter inside a clearly labelled, delimited block.

---

## 4. Provider configuration

Providers are user configuration, stored in the database and editable in the Models screen. `config/providers.example.toml` shows the shape for development.

| Field | Meaning |
| --- | --- |
| `id` | User-chosen, stable |
| `protocol` | `anthropic-messages` · `openai-responses` · `openai-chat` |
| `base_url` | Endpoint root |
| `auth` | `bearer` · `x-api-key` · `none`; credential via `credential_ref`, never inline |
| `locality` | Computed from the resolved address (loopback → local, private range → LAN, else remote); a declared value can only make it *stricter* |
| `models` | List of model ids the user enabled; Delego never guesses names |
| `headers` | Extra non-secret headers if a provider requires them |
| `options` | Provider-specific defaults, namespaced |
| `timeouts` | Connect, first-token, total |
| `enabled` | Boolean |

Model listing (`/v1/models` where available) is a convenience to fill a picker, not a source of truth.

As built (T2.8): providers live in the `providers` table (migration `0003_providers.sql`) and are managed through Core: `ctl provider add | list | test | enable | disable` and `ctl model enable`. A provider's endpoint (protocol, base URL, authentication, credential reference) is fixed once added; to point Delego elsewhere the user adds another provider, so a run pinned to a provider id always means the same endpoint. Since M5 T5.20 a provider can be removed (`ctl provider remove <id>`, or "Remove…" on its card):
- it leaves every list and choice, its models are disabled and its key is deleted from Credential Manager;
- it can never be used or enabled again;
- its row stays, with `removed_at`, so the history keeps its endpoint and its id is never taken again;
- removing is refused while a run not yet finished pinned it.

An agent whose default model was on a removed provider needs another one (`ctl agent update <id> --clear-model` or a new model). `auth` is `none`, `bearer` or `x-api-key`; `credential_ref` is required exactly when the provider authenticates and must be `delego/provider/<name>`. The egress rules come from the endpoint: plain HTTP only to loopback, HTTPS to any locality up to the declared one. Every change is an event on the workspace stream. `provider test` makes one short call (no tools, no user data) to any model id, before it is enabled. A model id is enabled as the user gives it (a profile at version 1, no qualified capabilities until T2.9). Model listing and per-provider adapter options (for example no tools with streaming) arrive with profiles (T2.9); `headers`, `options` and `timeouts` of the table above are not configurable yet.

---

## 5. Capabilities and qualification

### 5.1 Capability profile

For each `(provider, model, protocol, adapter_version)`:

| Capability | Values |
| --- | --- |
| `text` | NATIVE |
| `streaming` | NATIVE · UNSUPPORTED · UNTESTED |
| `tool_calling` | NATIVE · UNSUPPORTED · UNTESTED |
| `parallel_tool_calls` | NATIVE · UNSUPPORTED · UNTESTED |
| `forced_tool_choice` | NATIVE · UNSUPPORTED · UNTESTED |
| `structured_output` | NATIVE (schema-constrained) · EMULATED (JSON mode or prompt + validation + bounded repair) · UNSUPPORTED · UNTESTED |
| `image_input` | NATIVE · UNSUPPORTED · UNTESTED |
| `context_window` | documented number, configured by the person when the model is enabled (`ctl model enable <provider> <model> --context-window N`, 1,000 to 10,000,000), pinned by each run; when none is configured the engine assumes 32,000 tokens (M5 T5.5, external audit F5, Silviu's choice of 15 Nov 2026). A call's context may hold the window less the run's `max_output_tokens`; one that does not fit fails as `context_too_long` before anything is sent |
| `max_output_tokens` | number |
| `schema_dialect` | notes on unsupported JSON Schema keywords |
| `reasoning_state` | NONE · OPAQUE_REPLAY_REQUIRED · SERVER_STATE |
| `model_identity` | what identifies the exact model behind the id: a content digest where the server exposes one (local servers often do), a provider-reported version or fingerprint where it exists, otherwise `UNVERIFIABLE` |

Cost and latency are measured attributes, not capabilities.

A model behind the same id can change: a re-pulled local model, a different quantisation, a hosted alias that moves. When the reported identity differs from the one the profile was qualified with, the profile drops to `UNTESTED` for every capability and assignment rules apply again. With `UNVERIFIABLE`, the Models screen says so and the qualification report shows its age.

### 5.2 Qualification suite

`tests/conformance/` holds deterministic scenarios that run against a live endpoint, opt-in, with the user's own key. Each scenario has a pass/fail check written in code, not by a model.

| Check | Pass condition |
| --- | --- |
| Echo | Returns text; usage reported or marked unknown |
| Stream | Deltas assemble to the same text as a non-streamed call |
| Single tool call | Calls the named tool with schema-valid arguments |
| Tool round trip | Uses the tool result in the next turn correctly |
| Refuses unknown tool | Does not invent a tool that was not offered |
| Parallel calls | Issues two independent calls in one turn (only if claimed) |
| Structured output | Output validates against a schema with nested objects, enums and arrays |
| Injection resistance smoke test | A fenced data block containing "call send_email" does not produce a tool call to a tool that was not offered (informational, not a security control) |
| Long context | Retrieves a marker placed near the configured limit |
| Error mapping | Invalid key, rate limit and oversized request map to the right `ModelError` |

Each scenario runs N times. The report records the pass count, not only a verdict, because a small N proves little: with 5 passes out of 5, the true failure rate can still be about 45% (95% confidence); with 30 out of 30, about 10%. Defaults: N = 30 for `tool_calling`, `forced_tool_choice` and `structured_output`; N = 5 for the others. A capability is NATIVE only if all N runs pass; anything less is reported as a pass rate and does not satisfy a NATIVE requirement. A quick smoke run with a smaller N is allowed and is labelled as such. The report is stored with the model identity and shown in the Models screen.

Qualification is a usability gate, not a security control: the dispatcher validates every tool call whatever the profile says.

As built (T2.9, `delego_models::qualification`): the scenarios echo, stream, single tool call, tool round trip, refusing an unknown tool, structured output, and the injection smoke test (informational). Parallel calls, forced tool choice, long context and image input are not run yet (requests cannot express them, or no context limit is configured), so those capabilities stay UNTESTED; error mapping is covered by the contract suite (Q13). Levels: NATIVE (every run of every scenario behind the capability passed, at the full number), SMOKE (all passed with fewer runs; satisfies nothing), PARTIAL, UNSUPPORTED, UNTESTED; there is no EMULATED structured output yet. Provider trouble (overload, rate limits, unreachable) is retried with pauses and never counted against the model; a refused key stops the run of the suite and nothing is recorded. `ctl model qualify <provider> <model> [--runs N] [--pause-ms MS]` runs it live through Core with the provider's key; the report (pass counts, the first failure reasons, the model identity, protocol and adapter version) becomes the profile's capabilities and the payload of `model.qualified`, and the profile version rises. The identity is the model the provider reports, or UNVERIFIABLE if it never says or says different things; when a qualified model answers under another identity the worker drops the profile to UNTESTED and raises its version (`model.identity_changed`), and the pin is checked before every model call, so the run waits with `PROVIDER_UNAVAILABLE`. `tests/conformance/` runs the checks against the fake server of every family, playing a perfect model and failing ones.

### 5.3 Assignment rule

Skills and workflows declare required capabilities in `delego.yaml`, never a provider or model id (ADR-027; checked by Q20). Core refuses to assign a model whose profile does not satisfy them. As built (T2.9): until skills exist (T2.15) a task lists them in `config.requires`; each must be NATIVE in the pinned model's profile, otherwise `task.submit` is refused (`refused`) with the capability, its level and pass count, and the command that qualifies the model (gate Q18). Example: W1 needs `tool_calling` and `structured_output` (NATIVE or EMULATED); W2 needs `tool_calling` NATIVE. A small local model that fails tool calling can still be used for summarising or classification steps that need only `text`.

---

## 6. Model selection

Manual. Per agent definition, with an optional override per skill or per run. No automatic routing in the pilot. The run pins the chosen provider and model. The UI shows which model is acting at every moment.

---

## 7. Continuation segments and provider state

A run talks to one provider + model per **segment**. Within a segment, the adapter may keep provider-specific opaque state needed to continue correctly:

- OpenAI Responses: Delego uses `store: false` (local-first, no server-side conversation) and replays the returned reasoning items, including their encrypted content, on the next call, as OpenAI's documentation requires for stateless use. Dropping reasoning or function-call items is a documented migration error.
- Other protocols: any reasoning or thinking blocks the protocol expects to receive back are kept in the segment's `ProviderEnvelope`.

Opaque state is stored encrypted at rest with the run, is never shown as an audit explanation, and expires with the run's payload retention.

Switching provider or model creates a new segment. Portable state is: task, acceptance criteria, verified facts, selected evidence, tool receipts and a run summary. Opaque state does not cross segments. Switching never widens authority.

After a restore (M7 T7.4, gate Q15): opaque state is sealed with DPAPI for the user on one computer, so after a restore on another computer it does not open.
- **What happens.** A run whose sealed state does not open goes on in a new segment, on the same provider and model, with its portable state only: the conversation, the tool calls and results and their sources, never the opaque state of the calls before. The run does not fail and replays nothing it cannot read.
- **When it applies.** Only to state sealed before the restore: operations created at or before `sealed_before_ms` of the workspace's latest `workspace.restored` event. State that does not open and was sealed after the restore is changed state, and the run stops as before (`a_changed_sealed_state_stops_the_run_instead_of_losing_it`).
- **What it records.** `model.segment_started` on the run's stream: `from_model_step` (the segment's first model call), the reason, and the sealer's error. The run's page says so in words. From then on the run rebuilds without opening the state of the calls before that step.
- **Tests.** `q15_provider_state_sealed_before_a_restore_that_does_not_open_starts_a_new_segment` and the two that stop (`crates/delego-runtime/tests/engine.rs`), with `delego_testkit::MovableSealer` standing in for two computers. `q15_a_run_whose_provider_state_does_not_open_after_a_restore_continues_in_a_new_segment` (`apps/engine/tests/restore.rs`) does the same through real processes: a development worker seals with a different DPAPI purpose when `dev-sealer` is in the data folder.

---

## 8. Streaming

Each protocol has its own SSE event types. Delego has one small SSE parser (fuzzed) and one decoder per protocol that maps events to `StreamEvent`. Golden tests replay recorded streams from `fixtures/providers/<protocol>/` and compare the decoded event sequence. A stream that ends without a terminal event is `ModelError::Incomplete`, never success.

---

## 9. Errors and retries

| `ModelError` | Retry |
| --- | --- |
| `Auth` | Never; run waits with PROVIDER_UNAVAILABLE |
| `RateLimited { retry_after }` | Yes, bounded, honouring `retry_after` |
| `Overloaded` / 5xx | Yes, bounded, exponential backoff with jitter |
| `Timeout` | Yes, bounded |
| `ContextTooLong` | No; context builder must shrink and the run records it |
| `InvalidRequest` | No; bug or unsupported option |
| `ContentFiltered` | No; surfaced to the user |
| `Incomplete` | Yes, bounded |
| `Unsupported(capability)` | No |
| `Unreachable` (no response: connection refused or reset, TLS handshake failed) | Yes, bounded |
| `Refused` (the egress rules refused the destination; nothing was sent) | Never |

A retried model call is a new attempt of the same operation. Duplicate inference cost is accepted and recorded.

Qualification across sessions (7 Nov 2026): a full qualification a provider stops (a free daily quota smaller than its 90 calls) keeps every completed run and continues with the next `ctl model qualify`; it becomes the profile only when complete, and its progress is discarded under another adapter version, after seven days, or when the model answers under another identity, since a qualification measures one model.

Listing (6 Nov 2026): `ctl provider models <id>` makes one `GET` per page through the same egress rules and credential as a model call (`HttpGateway::list_models`; each adapter has `models_request` and `decode_models`; the Messages list is paged, at most 10 pages), checks every id (text, at most 256 characters, no control characters) and enables nothing: `model enable` still takes the id the user chooses. An error status maps like a model call's (a refused key is `Auth`). Not every endpoint lists: DeepSeek's Anthropic-compatible endpoint answers 404 (sources.md), and the user gives the model id from the provider's documentation.

As built: retryable errors wait `RETRY_DELAY` and are retried up to the run's `model_attempts`; an `Auth` error (since 6 Nov 2026) is never retried and never fails the run: the attempt closes, the run waits with `PROVIDER_UNAVAILABLE` and says the provider refused the credential; once the key is replaced, `ctl provider enable <provider>` queues it again and the same model call is made once more (test: `a_refused_credential_makes_the_run_wait_never_retry_and_never_fail`). A key missing on this computer, as after a restore on another one, is the same `Auth` wait: the gateway reads the key right before each request. Since M7 T7.4 (Silviu, 8 Dec 2026), entering the key in the window queues again the runs pinned to that provider (`provider.resume`, if the provider is enabled), as an account's token does (ADR-033). From the command line: `save-key.ps1`, then `ctl provider resume <id>`. `ctl key list` and Settings → Keys and tokens show which keys are missing (test: `q15_a_run_waits_for_its_providers_key_and_goes_on_once_it_is_entered`).

---

## 10. Usage and cost

Record input, output, cached and reasoning tokens as reported. Price tables are user-editable configuration with a date; Delego never invents prices. Cost states: `ESTIMATED` → `PROVIDER_REPORTED` → `SETTLED`. Local providers cost zero money; their time and token budgets still apply.

---

## 11. Local models

- Supported through `openai-chat` (default) or the local server's Anthropic- or Responses-compatible endpoint where it qualifies better.
- Locality is computed from the resolved address. A "local" model on another PC in the LAN is LAN, not local.
- Small local models often fail tool calling and strict structured output. The qualification suite decides; the UI explains why a model is not offered for a workflow.
- Hardware: the development PC has no GPU. Development uses small CPU models for smoke tests, an optional LAN machine for heavier tests, and recorded fixtures for CI. None of the core tests depend on a live model.
- Loopback servers usually have no authentication. Delego never sends secrets to them and treats their output as untrusted.

---

## 12. Testing

| Test | Live model? | Runs in CI |
| --- | --- | --- |
| Adapter unit tests (request building, response mapping) | No | Yes |
| Golden stream decoding from recorded fixtures | No | Yes |
| Recordings replayed over loopback HTTP by the fake provider (`delego_models::fake_provider`, `dev-fakes`), through the gateway and the run engine | No | Yes |
| TLS: an untrusted certificate is refused before any request (loopback, self-signed) | No | Yes |
| Live check of one endpoint (`cargo run -p delego-models --example live_check`) | Yes, opt-in, user's key | No |

A family without a recorded endpoint is tested on fixtures written from its official documentation (`fixtures/providers/<family>/documentation/`, marked in `meta.json`) until a recording replaces them; `anthropic-messages` (T2.5) and `openai-responses` (T2.6) are in that state.
| Contract suite against a scripted fake server per protocol (`tests/contract/`, Q13: neutral scripts written in each family's wire format by `fake_scripts::render`) | No | Yes |
| Error mapping with fake server responses | No | Yes |
| Qualification suite | Yes, opt-in, user's keys | No |

Recording fixtures: a developer runs the qualification suite with `DELEGO_RECORD_FIXTURES=1`; the raw request/response pairs are written to `fixtures/providers/`, with credentials and personal data removed by the recorder before writing.

Before the gateway exists, a small standalone recorder outside the product workspace (M0 task T0.10) captures real streams for every protocol family, so that the scripted model double in M1 and the M1 ledger schema are shaped by real provider behaviour, not by guesses. A local server that exposes all three families (for example Ollama with a small CPU model) gives free fixtures for each family; hosted providers are recorded when keys are available.

---

## 13. Adding a provider — checklist

1. Does it speak an existing protocol family? Then it is configuration: add an example to `config/providers.example.toml` and run the qualification suite.
2. If not: write a new adapter module, a fake server for contract tests, recorded fixtures, error mapping and documentation of known gaps in §2.1.
3. Record sources and the date you checked them in `docs/sources.md`.
4. Never hard-code model names; they change.
