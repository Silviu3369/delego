# M2 — Model Gateway and W1 (outline)

Status: outline only (revised for v0.3.1, 1 November 2026). The detailed task list is written after the M1 gate passes.

Objective: real models, any provider, read-only workload W1 driven through `ctl`, with no workload tied to one vendor (ADR-027).

Scope:

- `delego-models`: Delego message model; one `ProtocolAdapter` interface; SSE parser (fuzzed); decoders and adapters for `openai-chat`, `anthropic-messages`, `openai-responses`; fake servers per protocol for contract tests; recorded fixtures (from T0.10, extended).
- Golden tests: decoding each T0.10 fixture must produce the sequence the M1 scripted double mirrors (T1.6).
- HTTP clients built with proxies disabled and one shared resolver that applies the address rules at connect time (`security.md` §9, §11); TLS through the Windows certificate store if ADR-029 confirms `rustls-platform-verifier`.
- Provider configuration in the database; `ctl provider add|list|test`.
- Capability profiles with model identity, and the qualification suite (opt-in live runs with the user's keys; N = 30 for tool calling and structured output; pass counts reported).
- Workspace data policy and locality detection by connected address.
- ADR-021 spike: credential backend; implement `delego-secrets`.
- Context builder with token budgets and manifests.
- Artifact store (staging, hashing, promotion) and source ingestion.
- Retrieval: scoped FTS5 search with bounded passages.
- First-party skill `evidence-report` with `SKILL.md`, `delego.yaml` (capabilities only, no provider or model), schemas and evals.
- W1 end to end via `ctl` on at least **two providers that speak different protocol families** (hosted or local). A local endpoint (small CPU model or LAN machine) passes the contract suite and gets an honest qualification report; W1 runs locally only if a local model qualifies for tool calling.

Gates: Q13, Q18, Q19, Q20; W1 acceptance (artifact with citations, manifest per call, no side effect) on two protocol families.

Before starting: re-verify every provider fact in `model-gateway.md` §2 against current documentation and update `sources.md`.
