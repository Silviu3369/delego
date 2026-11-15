# External audit of Delego — 15 November 2026

> Kept as written. What was decided from it, and when each finding is handled: `docs/milestones/M5-generality.md`, "The external audit (15 Nov 2026)".

For: the AI coding assistant continuing the work, and Silviu.
Audited commit: `13a255d` (T5.2 done; M5 is the current milestone).
Written by: a second assistant asked by Silviu to audit the code, the architecture and the plan.

**How to use this report.** It is input, not a work order. `AGENTS.md` still rules: work only on the current milestone's tasks, in order, and stop and ask Silviu before anything that changes an ADR, a security rule or the milestone list. Every finding below ends with a proposal and says who decides. Nothing in the repository was changed by the audit except this file.

## 1. What was checked

- Read in full: `architecture.md`, `security.md`, `decisions.md`, `model-gateway.md`, `quality-gates.md`, `ux.md`, `M5-generality.md`, `M5-spikes.md`, the idea list.
- Read in full: `delego-policy`, the dispatcher (`delego-tools/src/dispatcher.rs`), `delego-ledger` (`dispatch.rs`, `leases.rs`, `propose`), the run engine (`delego-runtime/src/engine.rs`), the worker (`apps/engine/src/worker.rs`).
- Read in part: `core.rs` (task resolution, provider add), the egress address rules, the context builder, the desktop's capability file, CSP and agent presets, the architecture tests' rule list.
- Not read: the three protocol adapters, the qualification suite, the repository connector, `delego-skills`, `delego-win` beyond counts, most of the React screens.
- Run on Windows 11, all passed: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --exclude delego-engine --exclude delego-desktop`, `cargo deny check`, `cargo audit`.
- Not run: the tests of `delego-engine` and `delego-desktop` (they open the window and take the keyboard), the recovery, network and UI suites, the development-feature build.

## 2. What is good (keep it this way)

- Tests are about half of the Rust code (661 tests, roughly 57,000 lines in all). No `#[ignore]`, no `TODO`, no `unsafe` outside `delego-win` (64 blocks, each with `// SAFETY:`).
- Rules are enforced by code: the dependency matrix, network confinement, vendor names, the release feature set, gate-test protection.
- `delego-policy` is a pure function with an explicit rule order. Approval consumption is atomic with the move to DISPATCHING. An ambiguous outcome becomes UNKNOWN and is never retried blindly. The action digest binds artifact hashes. Locality is checked on the connected address.
- The documents match the code. The "as built" notes, ADR histories and review walkthroughs were accurate wherever the audit compared them.

## 3. Findings

Severity: **A** fix before the feature it blocks; **B** real gap, plan it; **C** improvement.

### F1 (A) — The lease expires during a long model or tool call

- **Where.** `LEASE_MS = 30_000` in `apps/engine/src/worker.rs`. `Engine::run_loop` renews only at the top of each step (`crates/delego-runtime/src/engine.rs`, the `ledger::renew` call). A model call may take up to 900 s (`EgressLimits` in `crates/delego-models/src/egress/client.rs`: first byte 120 s, total 900 s). The dispatcher's `call_timeout` is 30 s, equal to the lease.
- **Proved.** A scratch test (reverted) gave the engine a model that advances the test clock by 45 s during its call: the first `drive` returned `Err(Ledger(LeaseLost))`, the second returned `Succeeded`, with two `run.lease_claimed` events. The receipt of the slow call was kept, so nothing is repeated.
- **Effect today.** With the single sequential worker it heals within about a second, at the price of a warning, an extra claim and a `drive` that ends in an error. It will happen on most calls of a slow local model.
- **Effect with a second worker or a concurrent worker (F3).** Another worker claims the run in the middle of the call. For a model call the inference is paid twice. For a tool call the second worker finds a DISPATCHING operation with an open attempt and marks it UNKNOWN while the first is still calling; the first one's result is then refused as a stale fence. Safe by design, but a successful call ends in reconciliation.
- **Proposal.** Renew the lease while a call is awaited (a timer at about a third of the lease, beside the model call and beside the tool call), and stop dispatching when a renewal fails, as §8.6 already says. Test first, with the test clock: a call longer than the lease ends in one claim and no `LeaseLost`. No existing test covers a call longer than the lease.
- **Decides.** Not a milestone task today. Small, and inside M1's invariants; Silviu decides whether it goes in now or with T5.9.

### F2 (A) — A compromised WebView can send workspace documents to an endpoint it chooses, with no native confirmation

- **Status.** Found by reading the code. The attack was not executed.
- **Where.** The native confirmation of ADR-012 covers only `approval_decide`. `provider_add`, `model_enable`, `data_policy_set` and `account_add` are plain WebView commands (`apps/desktop/src-tauri/capabilities/default.json`). `Core::resolve` (`apps/engine/src/core.rs`) deserialises `RunConfig` from the task the WebView sends: `system`, `tools`, `max_class`, `data_class`, `budgets`. A task without a skill keeps the tools it names.
- **The path.** Add a provider whose `base_url` is the attacker's HTTPS server, `auth: none`; enable a model id; submit a task with no skill, tools `workspace.search` and `source.read` (R1, local, allowed by class default), `data_class: INTERNAL`. The default data policy lets `INTERNAL` go to `REMOTE`. The "model" answers with tool calls, and every tool result is sent back to it as context. For `CONFIDENTIAL` documents, `data_policy_set` first.
- **Why it matters.** `security.md` §1 and ADR-024 put a compromised WebView in scope, and §2 lists workspace documents as an asset. §14's rows for the WebView cover approvals, keys and tokens, not this.
- **Proposal, two parts.**
  1. T5.3 as planned, read strictly: from the desktop a task names an agent id, a goal, inputs and a data class; Core takes `tools`, `max_class`, `system` and the budget caps from the agent definition and the skill, never from the WebView. A task without an agent or skill is accepted only from `ctl` in development builds.
  2. A native confirmation, rendered from Core's record as for approvals, for the three changes that widen where data may go: adding a provider (its endpoint and locality), widening the data policy, adding an account (its destination). Narrowing and disabling need none.
  A Q8 test for each: the WebView alone cannot complete it.
- **Decides.** Silviu: it amends ADR-012 and `security.md` §5.3 and §14.

### F3 (A for routines) — The worker drives one run at a time

- **Where.** `apps/engine/src/worker.rs`, the main loop: `for run in runnable_runs { drive(...).await }`. The reconciliation pass is in the same loop.
- **Effect.** A run in a five-minute model call blocks every other run, every reconciliation and the closing of a cancelled waiting run. The Control room promises several agents working; a routine that fires while the person works waits behind their run.
- **Note.** `architecture.md` §8.7 lists a "concurrent operations" budget, and §22 lists concurrency caps under "Runaway agent"; neither exists. `Budgets` has model calls, tool calls, total tokens, output tokens and model attempts; wall-clock time is the deadline; there is no cost estimate.
- **Proposal.** Drive runs as separate tasks with a small cap (for example four), one writer thread as now. F1 must be fixed first: concurrency is what makes an expired lease harmful. The recovery suite then runs with two runs in flight.
- **Decides.** Silviu, as a task before T5.9.

### F4 (B) — Standing grants have no surface, and M5 relies on them

- **Where.** Grants exist in `delego-policy`, `delego-ledger` (`insert_grant`, revoke) and tests. There is no protocol message, no `ctl` command and no screen. `ux.md` §4.8 says "planned screen". M5 has no task for it.
- **Why now.** T5.0's decision for MCP read tools is "under a standing grant that fixes its server, tool and destination". T5.11 and T5.12 cannot show that path without a way to create the grant. `security.md` §5.1 also says enabling a routine that uses grants shows what can run unattended.
- **Second point, a rule to decide before the revoke button exists.** Rule 6 of `decide` denies any action inside the scope of a revoked grant, whatever else would allow it (test `a_revoked_grant_denies_even_with_a_matching_approval`), and `grants_of` returns revoked grants for ever. So revoking a broad grant (no connection, no destination) blocks that tool and operation in the workspace permanently, even with a fresh approval. Is a revocation a withdrawal of the standing permission, or a standing prohibition? The person pressing "revoke" will expect the first.
- **Proposal.** A task before T5.11: `grant.create` (completed by the native confirmation, since it lets actions run unattended), `grant.list`, `grant.revoke`; the Permissions screen; Q8 tests. Decide the revocation rule in the same task.
- **Decides.** Silviu (a policy rule and a new task).

### F5 (B) — No compaction, and one fixed context budget for every model

- **Where.** `Engine::build_context` marks every item `required: true`; `delego_context::Budgets::default()` is 120,000 estimated tokens, whatever the model. The profile's `context_window` is not used, and the long-context scenario is not run (`model-gateway.md` §5.2).
- **Effect.** A long run fails with `context_too_long`. A model with a 32,000-token window gets requests it cannot take and fails at the provider instead. W3 over many documents is the first workload likely to meet this.
- **Proposal.** Take the call budget from the pinned profile (a configured `context_window`, with a conservative default). Plan compaction as its own task with its ADR, since thinking blocks constrain what may be cut (`model-gateway.md` §2.1).

### F6 (B) — Taint carries no information

- **Where.** `ledger::taint(..., "model_response", ...)` after every model call. Every tool call follows a model answer, so every tool call is made by a tainted run.
- **Effect.** Rule 8's "reads that leave the machine from an untainted run" never applies. The Rule of Two reduces to: every R3 action and every egress asks, or needs a grant that fixes everything. That is safe, and M4 already recorded it. It also means approval fatigue grows with every tool that egresses, and the UI's "tainted" label says nothing.
- **Proposal.** Keep the rule. Either say plainly in `security.md` §3 that a run is tainted from its first model answer and remove the dead branch's promise from the documents, or take up `ideas.md` I-3 when a workload needs it. No code change proposed now.

### F7 (C) — Tools reach the model with a one-word description

- **Where.** `Engine::tool_specs` sends `descriptor.operation` as the description: "search", "read", "write", "publish". The skill's procedure explains the tools, which is why W1 works.
- **Effect.** A task without a skill, an MCP tool (whose own description is untrusted text) and weaker local models get almost nothing. Tool-calling accuracy will fall first on local models.
- **Proposal.** A `description` field on `ToolDescriptor`, written by Delego for its own tools; for MCP tools, the reviewed description the person accepted, never the server's live text.

### F8 (C) — The frontend has no unit tests and no lint

- 5,300 lines of TypeScript are checked by `tsc` and by window tests through UI Automation, which are slow and need the keyboard left alone. Rendering rules that matter for security (the four voices, model text never carrying controls, Markdown with HTML disabled) deserve fast tests of their own.

### F9 (C) — Small items

- `decisions.md`: the index lists ADR-021 as Proposed; its body says Accepted.
- `begin_attempt` re-checks an approval inside the transaction but not a grant: a grant revoked between the dispatcher's read and the write is still used for that one attempt. The window is milliseconds.
- In the dispatcher's transient-retry loop only `Deny` stops the retry; a grant that expired meanwhile does not.
- A call rejected before any operation exists is kept only in memory (`rejected` in `run_loop`) and is not counted against the tool-call budget. The result is recomputed after a restart; for `UnknownArtifact` it can differ from what the model saw.
- `rebuild` re-reads and re-parses every receipt at every step, so a run's cost grows with the square of its length. Fine for the pilot.
- Model answers are assembled whole; nothing streams to the window.

## 4. What is missing against the plan

Read from `architecture.md` §21, `M5-generality.md` and the open ADRs. M6 and M7 have no task lists yet, by the project's own rule.

| Planned | State at `13a255d` |
| --- | --- |
| M5: agent definitions in Core (T5.3) | Not started; agents are presets in `apps/desktop/src/presets.ts` |
| M5: W3 table skill, live, from the window (T5.4–T5.6) | Not started |
| M5: curated memory (T5.7–T5.8) | `delego-memory` is one line |
| M5: routines and Q14 (T5.9–T5.10) | Not started; no time zone library yet |
| M5: MCP client and tool servers (T5.11–T5.12) | `delego-mcp` is one line; the spike says it is feasible |
| M5: skills written in Agent Studio, disabling a tool (T5.13) | Not started |
| M6: installer, signing, updates (ADR-030 open), backup and restore (Q15), retention, run bundle export (Q21 bundle) | Not started; no retention code exists, payloads are kept for ever |
| ADR-022 OAuth, ADR-025 licence, ADR-028 local MCP containment | Open or proposed |
| Cost (`architecture.md` §8.7, `model-gateway.md` §10) | Usage is recorded; no prices, no cost state |
| Windows notifications and tray icon (`ux.md` §9) | Undecided (M3 or M6) |

## 5. Suggested order (for Silviu to accept or change)

1. F1, the lease, with its test. Small and isolated.
2. T5.3 with F2's first part; F2's second part once Silviu amends ADR-012.
3. T5.4 to T5.6 (W3), with F5's budget from the profile if W3 meets it.
4. F4, grants, before T5.11.
5. T5.11 and T5.12 (MCP) ahead of memory and routines: MCP is what gives agents more than four tools, and it tests the policy hardest.
6. F3, the concurrent worker, before T5.9.
7. T5.7 to T5.10, T5.13, T5.14 as written.

## 6. On direction

The control layer is the right product and it is built with care. The risk is the ratio of infrastructure to use: after M4 the product writes one kind of report and publishes one file. Three things decide whether it becomes useful in daily work, and none is a new security mechanism:

- **Grants that people can use** (F4), or every action outside Delego asks every time.
- **More tools**, which means MCP, reviewed.
- **Real use.** Every run so far used synthetic documents. A W1 run on Silviu's own documents, on a local or allowed model, should happen in M5, not at M6: each live run so far found what the fakes missed.

`ideas.md` I-1 (Delego as a gate for other MCP clients) reuses nearly all of M1 to M4 and would give daily use without waiting for every screen. It is worth deciding at the M5 gate.
