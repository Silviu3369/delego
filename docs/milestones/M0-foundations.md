# M0 — Foundations

Status: **done** (exit gate passed on 1 November 2026; task list revised for v0.3.1)
Objective: a repository where the architecture's rules are enforced by the build before any product behaviour exists.

No live model. No network calls. No product features. These rules apply to the product workspace; the fixture recorder (T0.10) is a manual tool outside it.

Work through the tasks in order. One task per commit (or small series of commits). Each task lists what "done" means; do not mark it done until those checks pass locally.

---

## T0.1 — Repository and workspace

- Initialise git with a `.gitignore` for Rust, Node and Tauri build output.
- `AGENTS.md` is the instruction file for every AI coding assistant; `CLAUDE.md` stays a one-line pointer to it (ADR-027). Do not add tool-specific rules anywhere else.
- `rust-toolchain.toml`: pin the current stable Rust version (look it up; do not guess) and include `rustfmt` and `clippy`.
- Root `Cargo.toml` as a workspace containing every crate listed in `architecture.md` §6, each as an empty library with a one-line crate doc comment saying what it owns. `tools/fixture-recorder` is listed under `exclude`, never as a member.
- `apps/engine` as a binary crate named `delego-engine`.
- `[workspace.lints]` with `rust.unsafe_code = "forbid"`; every crate opts in with `[lints] workspace = true`. Clippy warnings become errors through `-D warnings` in CI.
- `crates/delego-win` is the one exception: `forbid` cannot be relaxed by an inner `#[allow]`, so this crate does not inherit the workspace lints. It declares its own `[lints]` table with `unsafe_code = "deny"` and puts `#[allow(unsafe_code)]` on each individual function that needs it, each with a `// SAFETY:` comment. Check the Cargo documentation for the exact rules on combining `workspace = true` with crate-level lints before writing this.

Done when: `cargo build --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` succeed on Windows.

## T0.2 — Supply chain and CI

- `docs/dependencies.md` already exists; keep it current (purpose, licence, security relevance, update policy) for every dependency added from now on.
- Licence exceptions (ADR-029) are decided with Silviu at T0.8, when Tauri brings in most of the graph: run `cargo deny check`, list every licence outside the allow-list with the crate that brings it in, and stop for the decision. Exceptions go into `deny.toml` per crate, with a reason, never as a wider global allow-list. Until then a licence outside the allow-list fails `cargo deny check`, which is the intended default.
- `deny.toml` for cargo-deny: allow-list of licences (start with MIT, Apache-2.0, BSD-2/3-Clause, ISC, Unicode-3.0, Zlib; anything else needs a decision), deny unknown registries and git sources, warn on duplicate versions.
- `deny.toml` `[bans]`: deny model vendor SDK crates (ADR-027). Look up the current crate names on crates.io, do not guess, and record the list in `dependencies.md`.
- GitHub Actions workflow on `windows-latest`:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
  - `cargo deny check`
  - `cargo audit`
  - desktop: `npm ci`, TypeScript type check, lint
  - **gate protection**: a job that compares the pull request with its base and fails if a gate test (`q\d\d_*` under `tests/`) disappears or gains `#[ignore]`. Changing a gate test is allowed only with a commit trailer `Gate-Change: <reason>` that Silviu adds himself. This enforces the "never weaken a test" rule for any tool or person.
- Cache cargo and npm directories.

Done when: CI is green on the default branch; a pull request that adds a dependency with a disallowed licence fails; a pull request that adds a banned vendor SDK fails; a pull request that adds `#[ignore]` to a gate test fails.

## T0.3 — Architecture tests

In `tests/architecture/` (a test crate in the workspace):

- Read `cargo metadata --format-version 1` and enforce the full dependency matrix in `architecture.md` §6 (workspace crates a crate may depend on; anything else forbidden).
- Network confinement, two parts:
  - no workspace crate other than `delego-models`, `delego-tools` and `delego-mcp` has an HTTP client crate as a **direct** external dependency (depending on one of those three crates is allowed);
  - a root `clippy.toml` lists `std::net::{TcpStream, TcpListener, UdpSocket}` and the `tokio::net` equivalents under `disallowed-types`; the three network crates have their own `clippy.toml` without them. First check in the clippy documentation how `clippy.toml` is located per crate, then prove it with a deliberate violation.
- `delego-testkit` appears only in `[dev-dependencies]`. The release feature set contains neither `failpoints` nor `dev-approvals` (resolve it from `cargo metadata`).
- Vendor confinement (Q20, architecture part): no banned vendor SDK in the graph; vendor and product names (list kept in the test, for example anthropic, openai, deepseek, qwen, ollama, lmstudio) do not appear in Rust source outside `crates/delego-models/`.
- No source file outside `crates/delego-win` contains `allow(unsafe_code)`.
- Put the rule-checking logic in functions that take a dependency graph or a file list, and unit-test them with synthetic inputs that violate each rule, so the tests prove they can fail.

Done when: the tests pass on the real workspace and each synthetic violation is detected.

## T0.4 — Domain types (`delego-domain`)

- Id newtypes over UUIDv7: `WorkspaceId`, `TaskId`, `RunId`, `OperationId`, `AttemptId`, `EventId`, `ApprovalId`, `GrantId`, `ArtifactId`, `SourceId`, `ProviderId`, `ConnectionId`, `SkillId`.
- Enums from `architecture.md` §8.1 and §9: `RunStatus`, `WaitingReason`, `Phase`, `OperationStatus`, `SideEffectClass` (R0–R4), `DataClass`, `Locality`, `Taint`.
- A pure transition function for `RunStatus` and one for `OperationStatus` that return `Result<(), TransitionError>`. Unit tests cover every allowed and every forbidden transition (generate the forbidden set, do not hand-pick a few).
- `Taint` is monotonic: provide `join` only; no way to lower it.
- No vendor or provider names: the domain knows protocol families only as opaque ids (ADR-027).
- No I/O, no clock access, no randomness except id generation behind a small trait so tests can inject ids.

Done when: transition tests are exhaustive and pass.

## T0.5 — Canonical JSON and digests

- Implement or adopt RFC 8785 (JSON Canonicalization Scheme). If adopting a crate, record it in `dependencies.md` and check its test vectors.
- Safe-number rule (`architecture.md` §8.3): reject integers outside ±(2^53 − 1) and non-finite numbers before canonicalisation, with a typed error.
- `action_digest(tool_id, tool_version, schema_digest, connection_id, canonical_args, artifact_hashes) -> [u8; 32]`: SHA-256 over the RFC 8785 serialisation of the object with domain tag `"delego.action.v1"` and sorted artifact hashes, exactly as defined in `architecture.md` §8.3. No concatenation of fields.
- Property tests: key order and whitespace do not change the digest; any value change does; numbers follow the RFC rules; moving characters between adjacent fields (`"ab"`,`"c"` vs `"a"`,`"bc"`) changes the digest; artifact hash order does not.

Done when: RFC test vectors, the safe-number tests and the property tests pass.

## T0.6 — Protocol crate (`delego-protocol`)

- Envelope `{ v, id, corr, kind, body }` as in `architecture.md` §10.2.
- Framing: 4-byte little-endian length + UTF-8 JSON; reject frames over 4 MiB before allocating; reject invalid UTF-8.
- Typed error responses.
- JSON Schema generation for every message into `schemas/`; a test fails if the committed schemas are out of date.
- A fuzz target for the frame decoder (cargo-fuzz). It does not need to run in CI yet.

Done when: framing tests (empty, exact limit, over limit, truncated, invalid UTF-8, unknown `kind`, unknown `v`) pass and schemas are generated.

## T0.7 — Engine binary skeleton

- `delego-engine --role core|worker|ctl` (argument parsing crate recorded in `dependencies.md`).
- Structured logging with `tracing`, writing to `%LOCALAPPDATA%\Delego\logs\` in the real app and to a temp directory in tests (path injected, never hard-coded inside library crates).
- Each role starts, logs its version and exits cleanly. No behaviour yet.

Done when: each role runs and exits with code 0.

## T0.8 — Desktop skeleton

- Tauri 2 app in `apps/desktop` with React + TypeScript. Pin the exact Tauri version (look up the current stable 2.x release).
- Strict Content Security Policy (no remote sources, no `unsafe-eval`).
- Capability file for the main window: start from nothing, add only what the window needs to render. Read what `core:default` includes before using it and write down in the PR what was granted and why.
- No filesystem, shell, HTTP, opener or updater plugins (updates: ADR-030).
- The window shows "Delego — engine not connected". No commands yet.
- Spike, recorded in the PR: start `delego-engine --role core` from the shell, close the window, and check whether Core survives. If Tauri or WebView2 kills it (for example through a job object), write down what does and what fix you propose (`architecture.md` §5.1); do not implement the fix without asking.
- Run `cargo deny check` with Tauri in the graph and bring the licence list to Silviu for the ADR-029 decision; stop until it is decided.

Done when: `npm run tauri build` (or the exact command the scaffold creates; record it in `AGENTS.md`) produces an app that opens the window, and the Core-lifetime spike result is recorded.

## T0.9 — Developer documentation

- `README.md`: prerequisites (Rust toolchain, Node LTS, WebView2 runtime, Visual Studio Build Tools), how to build, test and run each role.
- Record the exact build, test and run commands in `AGENTS.md` under "Commands".

## T0.10 — Fixture recorder (outside the product)

Purpose: the M1 scripted model double and the M1 ledger schema are shaped by real provider streams instead of guesses (`model-gateway.md` §12).

- `tools/fixture-recorder/`: a small standalone tool or script. Not a workspace member, not built or run in CI, not used by product code. Run manually by Silviu with his own keys.
- Scenarios from a committed file: plain text, streamed text, one tool call, a tool round trip, structured output, an error (invalid key). Fixed prompts, no personal data.
- Per protocol family (`openai-chat`, `anthropic-messages`, `openai-responses`): raw request without credentials and raw response bytes (SSE as received) into `fixtures/providers/<protocol>/<provider>/<scenario>/`, plus a small metadata file (date, endpoint, model id, server version where known).
- Minimum coverage: all three families. A local server that exposes all three (for example Ollama with a small CPU model) gives this for free; add hosted providers when keys are available.
- Redaction before writing: drop authorisation headers and cookies, and refuse to write a file that contains the key that was used. A CI check scans `fixtures/` for credential patterns.

Done when: fixtures exist for all three protocol families and the CI scan passes.

**Decision (Silviu, 1 Nov 2026).** No local model server is installed by an agent; Silviu installs one when he decides, and the infrastructure only has to make it possible. The first provider is Gemini through Google AI Studio's free tier, using its OpenAI-compatible endpoint, so the first recordings cover `openai-chat` only. `anthropic-messages` and `openai-responses` are recorded when an endpoint for them is available (a local server Silviu installs, or another key). The recorder is written for that: one request builder per protocol family.

**Status.** `tools/fixture-recorder/record.mjs` (Node, no dependencies) and its self-test against a fake server on 127.0.0.1 (`selftest.mjs`: 15 checks, including that the key is never written and that a response echoing the key stops the recording); `ci/scan-fixtures-for-secrets.sh` with its self-test, both in CI. Silviu stored his Gemini key in Windows Credential Manager (`save-key.ps1`); the recording ran on 1 Nov 2026 with `gemini-3.8-flash`: all 7 scenarios HTTP 200 except `invalid_key` (HTTP 400), plus a real 503 kept as `error_overloaded_503`. The first run exposed two recorder faults (no timeout, no retry); both were fixed and covered by the self-test (17 checks) before the second run. 44 files, credential scan clean, the stored key in none of them.

---

## M0 exit gate

Status on 1 Nov 2026 (each ticked item was run and checked locally):

- [x] CI green on Windows: fmt, clippy, test, deny, audit, desktop type check, gate protection (GitHub Actions, windows-latest: runs 41301353479 for `ba8b49c` and 41301940259 for `b131de8`, every job and step green, 1 Nov 2026)
- [x] Architecture tests pass and detect each synthetic violation (dependency matrix, network, sockets, testkit, release features, vendors, `unsafe`)
- [x] Q20 architecture part passes
- [x] Domain transition tests exhaustive
- [x] Canonical JSON, safe-number and digest tests pass
- [x] Protocol framing tests pass; schemas generated and checked
- [x] Engine roles start and stop; desktop window opens; Core-lifetime spike recorded
- [x] Fixtures recorded for `openai-chat` (Gemini, 1 Nov 2026); the other two families when an endpoint exists (decision of 1 Nov 2026)
- [x] `dependencies.md` lists every dependency; ADR-029 decided
- [x] Silviu has read `decisions.md` and confirmed the accepted ADRs (1 Nov 2026)

Then open `M1-durable-core.md`.
