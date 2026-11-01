# M1 — Durable Core

Status: **done** (exit gate passed on 1 November 2026; task list revised for v0.3.1)
Objective: prove the execution and authority contract with **no live model and no network**. Everything external is a scripted double or a fake tool.

Gates to pass: Q1, Q2, Q3, Q7, Q9, Q10, Q11, Q17, Q21 (chain part) (see `quality-gates.md`).

Rule for this milestone: write the test for an invariant before the code that satisfies it. If a test needs to be weakened to pass, stop and ask.

---

## T1.1 — Storage (`delego-storage`)

- SQLite via the bundled build of the chosen crate (record it in `dependencies.md`; confirm FTS5 is compiled in, it is needed in M2).
- One writer per process: a dedicated thread owning the write connection, receiving commands over a channel. Readers use separate connections. Core and worker are separate processes and both write (`architecture.md` §11.1).
- Every write transaction starts with `BEGIN IMMEDIATE`. A write path that uses a deferred transaction is a bug.
- Pragmas on open: WAL, foreign keys on, a busy timeout, synchronous level chosen and justified in a comment.
- Migration runner: numbered SQL files in `migrations/`, applied in a transaction, recorded in a `schema_migrations` table, refusing to start on an unknown newer version.
- Migration `0001`: tables from `architecture.md` §9 needed now: `workspaces`, `tasks`, `runs`, `operations`, `attempts`, `events` (with `gseq`, `stream_id`, `payload_hash`, `prev_hash`, `hash`), `approvals`, `grants`, `artifacts` (minimal), `request_log` (for idempotent IPC commands). No `outbox` table.
- Timestamps in UTC milliseconds; the clock is injected, never read inside storage functions.

Done when: migration tests (fresh, re-run, unknown newer version), concurrent read-while-write tests, and a two-process write contention test (both processes writing in a loop, no lost or failed transaction) pass.

## T1.2 — Events and hash chain

- `append_event` writes the state change and the event in one transaction, assigning the per-stream `seq`, the global `gseq` and the chain fields (`architecture.md` §15.1).
- Unique `(stream_id, seq)`; a duplicate is an error, never a silent overwrite.
- `verify_chain(stream_id)` recomputes the chain and reports the first broken link.
- Subscribers read by `gseq` after a given value. Core learns about worker commits from a wake-up message, with `PRAGMA data_version` polling as fallback (verify its semantics in the SQLite documentation first).

Done when: a state change without its event is impossible through the public API (test it); replay from any `gseq` returns the same events in order; modifying, deleting, inserting or reordering an event row directly in SQLite is detected by `verify_chain` (Q21 chain part).

## T1.3 — Policy (`delego-policy`)

Pure function: `decide(&PolicyInput) -> Decision`.

- Implements `security.md` §3 (the four refinements), §4 (classes and inputs) and §5 (grants, approvals).
- Table-driven tests: at least one case per rule and per refinement, including
  - R0/R1/R2 allowed in scope; R3 needs approval; R4 denied
  - R3 allowed by a matching standing grant; denied when destination, account, parameter bounds, data class or expiry do not match
  - tainted run + standing grant with fixed destination → allowed; tainted run trying a destination not fixed by a grant → approval required
  - revoked grant → deny even with a matching approval
  - approval for a different digest → not accepted
  - expired or consumed approval → not accepted
  - exhausted budget → deny
- No I/O, no clock, no async. The architecture test already forbids the dependencies.

Done when: tests pass and every branch in `decide` is covered (measure coverage once and record the number in the PR).

**Status (1 Nov 2026).** Done. `delego_policy::decide` with 23 table-driven tests; the order of the rules is in the crate documentation. Coverage measured once with cargo-llvm-cov 0.9.1 on stable: 100% of regions (158), lines (115) and functions (15); branch coverage proper needs nightly, regions stand in for it. The first measurement found one uncovered condition (secret data in an R3 action that does not leave the machine); a test was added. Three deliberate mutations (ignore revoked grants, let tainted runs use loose grants, stop binding approvals to the digest) were each caught by two tests. Two readings of this list, **confirmed by Silviu on 1 Nov 2026**: a grant that does not match (destination, account, bounds, data class, expiry) simply does not apply, so the action needs approval; a *revoked* grant whose scope covers the action denies it, even with an approval.

## T1.4 — Ledger (`delego-ledger`)

- Operation lifecycle from `architecture.md` §8.3 with the transition function from M0 and the digest from T0.5.
- Operation id is created once per `(run_id, step_key)`; asking again returns the same id (this is what prevents duplicate operations on replay).
- Idempotency key derived from the operation id.
- Every write carries the run's fence (T1.5) and is rejected if stale.

Done when: replaying a step returns the existing operation; stale-fence writes are rejected.

## T1.5 — Leases and fencing

- Claim, renew and release as in `architecture.md` §8.6.
- The worker stops dispatching new operations if renewal fails.

Done when: two workers racing for one run produce exactly one owner; an expired lease is taken over with a higher fence; the old worker's writes fail.

## T1.6 — Test kit (`delego-testkit`)

- **Scripted model double**: returns a configured sequence of `StreamEvent`s per call (text, tool calls with arguments, "I'm done" text, errors). Lets a test say "on the 2nd call, propose `fake.write` with these arguments".
  - Besides hand-written sequences, include sequences that mirror the fixtures recorded in T0.10: tool-call arguments arriving in fragments, text and tool calls interleaved, usage at the end, a stream that ends without a terminal event. Each such sequence names the fixture it mirrors. In M2, golden tests decode that fixture and must produce the same sequence, which closes the loop.
- **Fake tools**, each counting real effects per idempotency key in a file the test can inspect after a crash:
  - `fake.read` — R1
  - `fake.write_idempotent` — R3, honours idempotency keys
  - `fake.write_nonidempotent` — R3, no idempotency; exposes `fake.write_query(request_id)` for reconciliation
  - `fake.slow` — sleeps, for cancellation tests
- **Failpoints**: a `failpoints` cargo feature, off in release builds. A failpoint named by environment variable can `abort` the process, return an error, or drop a response. Place failpoints at every boundary listed in `architecture.md` §8.5.
- `delego-testkit` is used only as a dev-dependency (architecture test from T0.3).

Done when: a test can start the worker as a child process, crash it at a named failpoint and inspect the effect counters.

**Status (1 Nov 2026).** Done for what exists today. The interfaces the doubles stand in for came first: the message model, `ModelGateway` and `assemble` in `delego-models` (tool calls recognised from their events, never from the finish reason; a stream without a terminal event or with an open tool call is `Incomplete`), and the `Tool` trait in `delego-tools`, whose `invoke` and `query` need a `DispatchToken` only that crate can create (two `compile_fail` doctests, each shown by mutation to fail for the right reason). Failpoints live in `delego-observability` behind the `failpoints` feature. The four fake tools write each real effect to an `EffectLog` file, synced before they answer; each has `before_effect` and `after_effect` failpoints and in-process faults (fail, lose the request, lose the response). Two `recorded_*` model sequences are checked against the recordings in `crates/delego-models/tests/recorded_shapes.rs`, the one place vendor names may appear (ADR-027); the others are marked hand-written. Limits: the worker does not exist yet, so the crash tests start the test binary itself as the child process, crash it before or after the effect and count effects from the parent; the same tests against the real worker come with T1.8 and T1.10. The failpoints at the boundaries of `architecture.md` §8.5 go into the dispatcher and the engine with T1.7 and T1.8, where those boundaries are.

## T1.7 — Tool dispatcher (`delego-tools`)

Implements steps 2–15 of `architecture.md` §8.3 for the fake tools:

- Parse tool-call arguments with a parser that **rejects duplicate member names** (RFC 8785 requires I-JSON input). `serde_json::Value` silently keeps the last duplicate (verified at T0.5): `{"to":"a","to":"b"}` becomes `{"to":"b"}`, so a component that read the text differently would see another action than the one digested and approved.
- Schema validation of arguments (including the safe-number rule), canonicalisation (`CanonicalArgs`), digest (`delego_ledger::digest::action_digest`).
- Intent commit before policy; policy decision recorded.
- Approval check and atomic consumption with the `DISPATCHING` transition.
- Credential resolution through a `CredentialRef` stub (real backend in M2).
- Timeouts, response size limit, attempts, receipts, `UNKNOWN` outcome on lost responses.
- Reconciliation: for tools that offer a query, resolve `UNKNOWN` by query; otherwise the run waits.
- The dispatcher is the only type that can invoke a tool: tool implementations are not public outside the crate.

Done when: unit and integration tests cover every step, and Q3 passes.

**Status (1 Nov 2026).** Done. First part: the ledger records the dispatcher writes (`delego_ledger::dispatch`, migration `0002_payloads.sql`). A policy decision is the payload of its event (`policy.allowed`, `operation.awaiting_approval`, `operation.denied`), so the event hash covers it. An approval is consumed in the same transaction as the move to DISPATCHING and only when it is approved, unconsumed, unexpired, for this operation and its digest, and for this policy version; an operation awaiting approval is dispatched only by consuming one. Attempts are numbered, one open at a time; the receipt is committed with SUCCEEDED; re-sending an UNKNOWN operation keeps it UNKNOWN until the outcome is known; `settle` records what a query established. Eleven integration tests; nine mutations of the approval and attempt rules were each caught (one survived at first, two tests were added). Every operation event names its operation in its payload. A DISPATCHING operation always has exactly one open attempt (a retry closes one and opens the next in one transaction), so after a crash an open attempt means UNKNOWN.

Second part: the dispatcher in `delego-tools`. Arguments are parsed by a strict parser that rejects duplicate member names, validated against an in-house JSON Schema subset (schemas outside it are refused at registration; every object must forbid unnamed members), canonicalised and digested; then intent, policy, approval, credential, call with timeout, receipt. Policy runs again before every attempt, so a revocation between attempts stops the retry. Only transient failures are retried, with the same idempotency key; a lost response, a timeout or an interrupted call makes the operation UNKNOWN, and `reconcile` resolves it by query or by re-sending with the same key to a tool that honours keys, otherwise it waits for the user. Credentials come from a `CredentialStore` stub in `delego-secrets`; the test checks the secret never reaches SQLite. Receipts above the size limit are replaced by their size and hash. Failpoints sit at the boundaries of `architecture.md` §8.5 (`dispatch.before_intent`, `after_intent`, `before_invoke`, `after_invoke`, `after_receipt`). 22 integration tests, among them `q03_dropped_response_becomes_unknown_and_query_resolves_it`; seven mutations of the dispatcher (no recheck before retry, blind retry of an ambiguous call, a query that assumes success, lenient JSON, unbounded receipts, interrupted treated as failed, timeout treated as definite) were each caught, one after a test was strengthened. The run's waiting state (WAITING with RECONCILIATION or APPROVAL) is the engine's part, T1.8.

## T1.8 — Run engine (`delego-runtime`)

- Loop: claim lease → build context (stub that records a manifest) → call model double → handle tool calls through the dispatcher → check completion → next step or terminal state.
- Waiting states and resume (approval, user input, retry delay, reconciliation).
- Budgets from `architecture.md` §8.7 enforced before each dispatch.
- Cancellation from §8.8.
- Completion checks from §8.9: a "done" message without required artifacts or receipts does not succeed.

Done when: Q10 and Q11 pass and a scripted happy path (read → write with approval → done) succeeds.

**Status (1 Nov 2026).** Done. `delego_runtime::Engine::drive` claims the lease and loops: cancel flag, deadline, rebuild the conversation from the ledger (task goal, model receipts, tool outcomes), next step. Nothing about the conversation is stored except what the ledger already holds, so any worker can continue a run at any time. Model calls are operations of kind MODEL with step keys `model-<n>`; tool calls go through the dispatcher with step keys `tool-<n>-<i>`; a context manifest is recorded before every model call (`context.built`). Waiting states: APPROVAL (an approval request), RECONCILIATION (an unknown outcome; `Engine::reconcile` continues the run once the dispatcher establishes it), RETRY_DELAY (a retryable model error; the call is repeated under its open attempt, up to `model_attempts`), USER_INPUT (the model calls `delego.ask_user`; `ledger::provide_input` answers and requeues). Budgets checked before every model call and every new dispatch: model calls, tool calls, total tokens, the deadline (wall clock); monetary cost waits for providers that report it (M2) and operations run one at a time. Cancellation is a durable flag checked before every step; closing cancels never-dispatched operations and lists completed and unknown effects. Completion checks: required receipts, required artifacts, no unresolved operation; a failing run is FAILED with the failures listed. Model responses and tool output taint the run. Run lifecycle records in `delego_ledger::runs` (6 tests). 20 engine tests, among them the happy path, `q10_*` (3) and `q11_*` (7: cancel during a model call, during a tool call, while waiting; model-call, tool-call and token budgets; deadline). Ten mutations of the engine (no cancel check, no deadline, each budget, each completion check, retrying every model error, no taint after a model response) are each caught; the check for unresolved operations survived at first, because the rebuilt conversation stops at the first unresolved operation, and is now covered by a test that plants an orphan operation. Retry delays and decided approvals are requeued by Core's scheduler in T1.9; until then tests requeue them.

## T1.9 — Core, named pipe and `ctl`

- `delego-win`: create the pipe with the security descriptor from `security.md` §6; get client and server process ids; read a process's token user SID; resolve process image paths. Each `unsafe` block has a `// SAFETY:` comment.
- Pipe name with the random per-user component stored in `%LOCALAPPDATA%\Delego\run\pipe-name` (path injected in tests).
- Core: pipe server, request validation, idempotent commands by request id, worker supervision inside a job object with kill-on-close (start, restart with backoff, stop), wake-up messages, event subscriptions.
- `ctl` commands: `task submit <file.json>`, `run show <id>`, `run watch <id>`, `approval list`, `run cancel <id>`, `health`, `events verify <stream>`. `approval decide <id> approve|deny` exists only with the `dev-approvals` feature (ADR-012); the native confirmation that replaces it in release builds comes with the UI in M3.
- Client side verifies the server before sending: token user SID first, then executable (`security.md` §6).
- Core lifetime (from the T0.8 spike, `architecture.md` §5.1): when the shell starts Core, Core must survive the window closing *and* a launcher job with `KILL_ON_JOB_CLOSE`. Propose the mechanism (breakaway or an out-of-job launch) to Silviu before implementing, and test both cases now that Core stays running.

- Development workers (feature `dev-fakes`, decided by Silviu on 1 Nov 2026): the fake tools live in `delego-tools` and a scripted model in `delego-models` behind `dev-fakes`, banned from release builds like `dev-approvals` and `failpoints`; `delego-testkit` re-exports them. A run's model script comes from its task file and is refused by any other build.

Done when: Q9 and Q17 pass on Windows, the happy path from T1.8 can be driven entirely through `ctl` built with `dev-approvals` and `dev-fakes`, and a release-profile build of `ctl` has no `approval decide` command (test it).

**Status (1 Nov 2026).** Done, in three commits. Decided by Silviu: Core leaves a launcher's job by breakaway when allowed, otherwise runs inside it with a lasting notice (the notice shows in the window from M3); fake tools and a scripted model live behind `dev-fakes`.

- `delego-win` (windows-sys 0.61.2): token user SID of any process, image path, the pipe with the descriptor of `security.md` §6 (read back from Windows in a test), first-instance and remote-client rejection, client and server process ids, `KillOnCloseJob`, `spawn_detached`. Both launcher cases are tested with real jobs.
- Protocol: 16 new message kinds with generated schemas (`task.submit`, `run.get`/`run.state`, `run.watch`/`run.events`, `run.cancel`, `approval.list`/`approval.pending`, `approval.decide`/`approval.decided`, `events.verify`/`events.verified`, `worker.hello`/`worker.wake`) and the error codes `not_found`, `refused`, `conflict`.
- Core: the pipe name `delego-<SID>-<64 hex>` in `run/pipe-name`, kept across starts; refuses to start (exit code 3) if the name is taken. Checks every client (current user, an executable of this installation) before reading anything; at most 32 connections and 200 requests per second per connection. `task.submit`, `run.cancel` and `approval.decide` are idempotent by envelope id (the run id is the request id; answers are kept in `request_log`). Supervises the worker in a kill-on-close job with growing restart delays; wakes it with `worker.wake`; requeues runs whose retry delay passed or whose approval was decided. `approval.decide` is accepted only in `dev-approvals` builds. Approvals carry their subject (tool, operation, class, destination, account, canonical arguments, digest), stored with the request, so `approval list` shows exactly what the digest covers.
- Worker: connects and checks Core like `ctl`, drives runnable runs on every wake-up and at least once a second, retries reconciliation every 5 s. Without `dev-fakes` it has no tools and no model, and a run fails cleanly with `model_error_unsupported` (tested).
- `ctl`: checks the server's token user, then its executable, before sending anything; prints every answer as a JSON line.
- Tests: `delego-win` (8 on Windows), engine unit tests (5: server and client decisions, including the genuine executable run by another user, simulated), `ipc.rs` (9: `q09` genuine `ctl` served, foreign executable rejected; `q17` squatted name refused, impostor server refused before anything is sent, name not derivable from the SID; the worker dies with Core; a run without a model; typed errors; no `approval decide` without `dev-approvals`), `e2e.rs` with `dev-approvals,dev-fakes` (the T1.8 happy path entirely through `ctl`, and cancelling a waiting run through `ctl`). The process-level tests passed five runs in a row. `ci/check-all.sh` and CI run the development build too (clippy and tests).
- Found and fixed on the way: an approval of a cancelled operation was still listed as pending; now an approval is pending, and can be decided, only while its operation waits for it.
- Manual, once per release (Q9, Q17): a second user account connecting, and the genuine `delego-engine.exe` run as server by another user. Not automated: tests cannot create accounts.

## T1.10 — Gate tests

Write the gate tests in `tests/recovery/` and `tests/security/` named after their gate ids (including `q21_*` for the chain). Run the recovery suite 20 times in a loop locally; it must pass every time (flaky recovery tests hide real bugs).

**Status (1 Nov 2026).** Done.

- `tests/recovery/main.rs` (Q1, Q2), with real processes: Core, its supervised worker and `ctl`. For Q1 the worker is killed once at each boundary of `architecture.md` §8.5 by an `abort-once` failpoint (new: aborts only the first process that gets there, marked by a file, so the worker Core restarts passes the same point): before intent commit, after intent commit, just before the tool call, just after it (and inside the tool right after its effect), after the receipt commit, and around a model call; each for a tool that honours idempotency keys and one that can be asked. Each case checks that the worker was really killed there, that no effect happened twice, that every operation ended in a defined state, the run's end state and the event chain. Q2: a pending approval survives restarting Core and the worker and works once (a second use is refused); an expired one is refused and the operation closes as denied; an edited proposal gets its own approval and digest, and the first approval cannot be revived.
- For Q2 the approval lifetime is now pinned per run (`approval_ttl_ms`, default 24 h), and Core's scheduler requeues a run whose approval expired undecided, so the dispatcher closes it instead of the run waiting forever.
- `tests/security/main.rs` (Q9, Q17 with real processes), moved from `apps/engine/tests/ipc.rs`. The lower-level parts stay next to their code; Q3, Q10, Q11 and Q21 stay with the crates they test. `docs/quality-gates.md` now names the exact place of every M1 gate test.
- `ci/recovery-suite.sh [runs]` runs the recovery suite (Q1, Q2, plus the `q03_`, `q10_` and `q11_` tests) N times and stops at the first failure. **It passed 20 consecutive runs on 1 Nov 2026.** `ci/check-all.sh` and CI run the recovery tests once on every change.

## T1.11 — Review walkthrough for Silviu

Write `docs/review/M1-policy-and-dispatch.md`: a plain-language walkthrough of `decide`, the dispatcher flow and the recovery rules, with links to the exact functions and the tests that prove each rule. This is the input for the ADR-005 review checkpoint.

**Status (1 Nov 2026).** Written: [`docs/review/M1-policy-and-dispatch.md`](../review/M1-policy-and-dispatch.md). Every test it names was checked to exist. Waiting for Silviu's reading (exit gate below).

---

## M1 exit gate

- [x] Q1, Q2, Q3, Q7, Q9, Q10, Q11, Q17, Q21 (chain) pass on Windows CI (GitHub Actions run 41348480179, commit `a05f253`, 1 Nov 2026; every `qNN_` test in the log passed)
- [x] Recovery suite passes 20 consecutive local runs (1 Nov 2026)
- [x] Happy path driven end to end through `ctl` (dev build); release `ctl` cannot decide approvals (`apps/engine/tests/e2e.rs`, `a_build_without_dev_approvals_has_no_approval_decide`)
- [x] No network access anywhere in the codebase yet (architecture test and clippy socket ban; the ban was checked to reject a `tokio::net::TcpStream` once `tokio/net` was enabled for the pipe)
- [x] `docs/review/M1-policy-and-dispatch.md` written
- [x] Silviu has read the walkthrough and the policy crate and confirms he can follow them; if not, simplify before M2 (confirmed by Silviu on 1 Nov 2026)

Then the M2 task list is written, using what M1 taught us: `docs/milestones/M2-model-gateway.md`.
