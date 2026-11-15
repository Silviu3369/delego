# M1 review walkthrough: policy, dispatch and recovery

For Silviu, as input to the ADR-005 review checkpoint (M1 T1.11). It explains, in plain language and in the order things happen, how Delego decides whether an action may run, how the one path to a side effect works, and what happens after a crash. Every rule links to the function that enforces it and to the tests that prove it. Line numbers are those of 1 November 2026; the function names stay valid if they move.

Read it with the code open. The three crates to read yourself are small on purpose: `crates/delego-policy` (one file), `crates/delego-tools/src/dispatcher.rs`, and `crates/delego-ledger/src/dispatch.rs` with `operations.rs` and `leases.rs`.

---

## 1. The words

- **Run**: one attempt to do one task. It has a status (QUEUED, ACTIVE, WAITING, SUCCEEDED, FAILED, CANCELLED, EXPIRED) and, while it waits, a reason (APPROVAL, USER_INPUT, RETRY_DELAY, RECONCILIATION).
- **Step**: one thing a run does: a model call (`model-<n>`) or a tool call (`tool-<n>-<i>`). The step key is stable: after a crash the same step has the same key.
- **Operation**: the durable record of one step, created before anything happens. One per step, never two.
- **Action digest**: a SHA-256 fingerprint of exactly what a tool call would do (tool, version, schema, account, canonical arguments). Change one character of the arguments and the digest changes.
- **Approval**: your yes or no for one digest, once, before it expires.
- **Grant**: standing authority you gave in advance, scoped to a tool, an operation, an account, a destination and parameter bounds, with an expiry.
- **Fence**: a number that grows every time a worker takes over a run. Every write carries it; a worker whose fence is old can change nothing.
- **UNKNOWN**: the effect may or may not have happened. Delego never guesses: it asks, re-sends safely, or waits for you.

---

## 2. The decision: `delego_policy::decide`

[`decide`](../../crates/delego-policy/src/lib.rs#L199) is a pure function. It gets everything as input (the time, the run's workspace and taint, the envelope, the budget, the action, the grants, the approvals) and answers **Allow**, **RequireApproval** or **Deny**, with the reason and the policy version (`delego.policy.v1`). No database, no clock, no model, no randomness: the same input always gives the same answer.

The rules are checked in a fixed order. A Deny always wins over anything a grant or an approval would allow.

| # | Rule | Answer | Tests (`crates/delego-policy/tests/decide.rs`) |
| --- | --- | --- | --- |
| 1 | Destructive actions (R4) are never allowed in the pilot | Deny | `r4_is_denied_even_with_an_approval_and_a_grant` |
| 2 | The action must be in the run's workspace | Deny | `an_action_in_another_workspace_is_denied` |
| 3 | The tool and its class must be inside the run's envelope; an approval cannot widen it | Deny | `a_tool_outside_the_envelope_is_denied`, `a_class_above_the_envelope_is_denied_even_with_an_approval` |
| 4 | No tool calls left in the budget | Deny | `an_exhausted_budget_is_denied_for_every_class` |
| 5 | Secret data (credentials) never leaves the machine | Deny | `secret_data_never_leaves_even_with_an_approval_or_grant`, `secret_data_in_a_local_side_effect_is_denied_but_a_local_read_is_allowed` |
| 6 | A revoked grant that covers the action denies it, even with an approval (your decision of 1 Nov 2026). *Changed on 15 Nov 2026 (M5 T5.17): revoking withdraws the grant, and this rule is gone* | Deny | `a_revoked_grant_denies_even_with_a_matching_approval`, since T5.17 `revoking_a_grant_withdraws_it_and_the_action_asks_again` |
| 7 | You said no to this exact digest | Deny | `a_denied_approval_denies_this_digest` |
| 8 | Actions that need no authority: R0, R2, local reads, reads that leave the machine from an untainted run | Allow | `r0_r1_r2_are_allowed_in_scope`, `a_tainted_local_read_is_allowed` |
| 9 | Everything else (R3, or a tainted run sending a request off the machine): a usable grant, else an approval of this digest, else ask | Allow / RequireApproval | `r3_needs_approval_by_default`, `r3_is_allowed_by_a_matching_grant`, `r3_is_allowed_by_an_approval_for_this_exact_digest` |

Details of rule 9:

- A grant that does not match (destination, account, bounds, data class, expiry) simply does not apply, so the action needs approval (your decision of 1 Nov 2026): `a_grant_that_does_not_match_leaves_the_action_needing_approval`. The match is [`grant_scope_matches`](../../crates/delego-policy/src/lib.rs#L262) plus [`usable_grants`](../../crates/delego-policy/src/lib.rs#L289).
- A tainted run (one that read a web page, a document, a model answer or tool output) may use a grant only if the grant fixes the destination, the account and the bounds, so injected text cannot choose where data goes: `a_tainted_run_may_use_a_grant_that_fixes_destination_account_and_bounds`, `a_tainted_run_needs_approval_when_the_grant_does_not_fix_everything`.
- An approval counts only if it is for this digest, approved, not consumed, not expired and given under this policy version ([`usable_approvals`](../../crates/delego-policy/src/lib.rs#L311)): `an_approval_for_another_digest_is_not_accepted`, `expired_consumed_undecided_or_outdated_approvals_are_not_accepted`.
- The answer does not depend on the order of grants or approvals: `the_decision_does_not_depend_on_the_order_of_grants_or_approvals`.

Coverage measured once (T1.3): 100% of regions, lines and functions; three deliberate mutations were each caught by two tests.

---

## 3. The one path to a side effect: the dispatcher

Only [`Dispatcher`](../../crates/delego-tools/src/dispatcher.rs) can call a tool. A tool's `invoke` needs a `DispatchToken`, and only `delego-tools` can create one: code anywhere else that tries does not compile (two `compile_fail` doctests on [`DispatchToken`](../../crates/delego-tools/src/tool.rs), each shown by mutation to fail for the right reason).

[`dispatch`](../../crates/delego-tools/src/dispatcher.rs#L357) takes one tool call the model proposed, for one step, and moves it as far as it can. You can call it again for the same step at any time (after a crash, after you decide, after a new worker took over); it continues from what the ledger says.

1. **Check the call** ([`check`](../../crates/delego-tools/src/dispatcher.rs#L280)). The tool must exist. The argument text is parsed by a strict parser that refuses duplicate member names: `{"to":"a","to":"b"}` would otherwise read as `b` in one place and `a` in another, so you could approve one thing and another would run. The arguments must match the tool's schema, a strict subset of JSON Schema in which every object forbids members it does not name; a schema outside the subset is refused when the tool is registered. Numbers must be safe (no huge integers, no infinities). Then the arguments are put in canonical form and the digest is computed. A call that fails here creates nothing and runs nothing; the model is told why. Tests: `invalid_calls_are_rejected_before_any_record` (`crates/delego-tools/tests/dispatcher.rs`), `duplicate_member_names_are_rejected_at_every_depth` (`src/json.rs`), `schemas_outside_the_subset_are_refused` (`src/schema.rs`).
2. **Commit the intent** ([`intent`](../../crates/delego-tools/src/dispatcher.rs#L377), [`ledger::propose`](../../crates/delego-ledger/src/operations.rs#L85)). The operation is written, PROPOSED, before anything else. The same step always gets the same operation; the same step with a different action is refused: `an_edited_action_is_another_step_and_needs_its_own_approval`.
3. **Ask policy** ([`decide`](../../crates/delego-tools/src/dispatcher.rs#L310) builds the exact input). The decision is stored as the payload of its event, so the event's hash covers it ([`ledger::record_decision`](../../crates/delego-ledger/src/dispatch.rs#L235)).
   - Deny: the operation is closed as DENIED for good: `a_user_denial_closes_the_operation_for_good`, `budget_and_envelope_are_enforced_before_any_call`.
   - RequireApproval: an approval request is stored against the digest, with an expiry, together with its **subject**: tool, operation, class, destination, account, canonical arguments and digest. That is what you see in `approval list`, exactly what the digest covers. The run waits: `a_write_waits_for_approval_then_runs_once_with_the_credential`.
4. **Recheck right before the call.** When the run continues, policy runs again with the current grants, revocations and budget. An approval that expired meanwhile closes the operation as denied: `an_approval_is_not_used_after_it_expires`. A grant revoked meanwhile denies it: `a_grant_allows_without_asking_and_its_revocation_stops_the_next_call` (since M5 T5.17 the action asks again: `a_grant_allows_without_asking_and_its_revocation_makes_the_next_call_ask`).
5. **Consume the approval and open the attempt in one transaction** ([`ledger::begin_attempt`](../../crates/delego-ledger/src/dispatch.rs#L381)). The approval is used only if it is approved, unconsumed, unexpired, for this operation and this digest, and for this policy version; otherwise nothing changes. An operation waiting for approval can be dispatched only by consuming one. Tests (`crates/delego-ledger/tests/dispatch.rs`): `an_approved_approval_is_consumed_with_the_move_to_dispatching_once`, `unusable_approvals_are_rejected_and_change_nothing` (expired, not decided, denied, another action, another operation with the same digest, the same operation with a changed digest, an older policy version), `waiting_operations_dispatch_only_with_their_approval`. Nine mutations of these rules were each caught.
6. **Resolve the credential** of the run's account, right before the call, never earlier and never into the model's context. Test: `the_credential_reaches_the_tool_and_is_never_stored` (it also scans the database file for the secret).
7. **Call the tool** ([`call`](../../crates/delego-tools/src/dispatcher.rs#L629)) with a timeout and the operation's idempotency key, which stays the same for every attempt.
8. **Commit the outcome** ([`ledger::end_attempt`](../../crates/delego-ledger/src/dispatch.rs#L466)).
   - Done: the receipt is committed with SUCCEEDED in one transaction (an oversized receipt is replaced by its size and hash).
   - Definite failure: FAILED.
   - Transient failure (busy, rate limited; the effect certainly did not happen): policy is checked again, then a new attempt with the same key, up to a limit. A retry closes one attempt and opens the next in one transaction, so a DISPATCHING operation always has exactly one open attempt. Tests: `transient_failures_are_retried_as_attempts_with_the_same_key`, `a_revocation_between_attempts_stops_the_retry`.
   - Ambiguous (response lost, timeout): **UNKNOWN**. Never retried blindly: `q03_dropped_response_becomes_unknown_and_query_resolves_it`, `a_timeout_is_an_unknown_outcome_and_a_tool_that_cannot_tell_waits_for_the_user`.

Seven mutations of the dispatcher (no recheck before a retry, a blind retry of an ambiguous call, a query that assumes success, lenient JSON, unbounded receipts, an interrupted call treated as failed, a timeout treated as definite) were each caught. The test `every_effect_has_a_ledger_entry` checks that every effect a fake tool made has an operation and an attempt.

---

## 4. When something goes wrong

### Unknown outcomes: reconciliation

[`reconcile`](../../crates/delego-tools/src/dispatcher.rs#L733) settles an UNKNOWN operation only without guessing:

1. If the tool can answer "did the call with this key happen?", it asks, and records SUCCEEDED (with the receipt) or FAILED ([`ledger::settle`](../../crates/delego-ledger/src/dispatch.rs#L553)). Tests: `q03_...`, `a_lost_request_is_settled_as_not_happened_by_query`.
2. Otherwise, if the tool honours idempotency keys, it re-sends with the same key: a reconciliation step, so the operation stays UNKNOWN until the answer comes back (your decision of 1 Nov 2026). Test: `an_unknown_idempotent_call_is_resent_with_the_same_key`.
3. Otherwise it stays UNKNOWN and the run waits for you.

UNKNOWN never goes back to DISPATCHING, so "no blind retry" has no exception.

### Crashes: the recovery rules (architecture.md §8.5)

The run engine ([`Engine::drive`](../../crates/delego-runtime/src/engine.rs#L300)) stores nothing of its own: on every step it rebuilds the conversation from the ledger ([`rebuild`](../../crates/delego-runtime/src/engine.rs#L497)) and takes the next step. So any worker can continue any run, and a crash anywhere leaves a state the next worker understands:

| Interrupted | What the next worker does | Proven by (`tests/recovery/main.rs`, real processes, the worker killed with `abort-once` failpoints) |
| --- | --- | --- |
| Before the intent was committed | Proposes again; nothing had happened | `q01_killed_before_intent_commit` |
| After the intent, before dispatch | Finds the same operation (same id, same key) and continues | `q01_killed_after_intent_commit` |
| Just before the tool call (attempt open) | The open attempt means UNKNOWN; reconciliation re-sends (idempotent tool: one effect) or asks (the other tool: it did not happen, so FAILED) | `q01_killed_just_before_dispatch` |
| Just after the call, before the receipt | UNKNOWN; reconciliation finds the effect; it happened once | `q01_killed_just_after_dispatch_before_receipt_commit` |
| After the receipt | Replays the stored receipt; no second call | `q01_killed_after_receipt_commit` |
| Around a model call | Repeats the call under the same open attempt (a duplicate model call is accepted, a duplicate effect is not) | `q01_killed_around_a_model_call` |
| While an approval waits, Core and worker restarted | The same approval, with the same subject; it works once | `q02_a_pending_approval_survives_restarting_core_and_worker_and_works_once` |

In every case the test checks: the worker really was killed at that point; no effect happened twice; every operation ended in a defined state; the run finished; the event chain verifies. The suite ran 20 times in a row without a failure (`bash ci/recovery-suite.sh 20`).

### Two workers: leases and fences

A worker owns a run only while it holds the run's lease ([`ledger::claim`](../../crates/delego-ledger/src/leases.rs#L69)); each claim raises the fence, and every write checks it. A worker that lost its lease can change nothing, even if it is still running: `writes_with_a_stale_fence_are_rejected_and_change_nothing`, `a_stale_fence_stops_the_dispatcher_before_any_call`, `stale_fences_change_nothing`. Fencing cannot undo a request an external system already accepted; that is what reconciliation is for.

### Cancelling and budgets

Cancelling is a durable flag first; the run closes before its next step. Operations that never ran are closed as CANCELLED (your decision: not as DENIED); finished effects are listed, not undone. Budgets (model calls, tool calls, tokens, the deadline) are checked before every model call and every new dispatch. Tests (`crates/delego-runtime/tests/engine.rs`): `q11_cancel_during_a_model_call_dispatches_nothing`, `q11_cancel_during_a_tool_call_lists_it_and_stops_before_the_next_step`, `q11_cancel_while_waiting_cancels_the_waiting_operation`, `q11_an_exhausted_*`, `q11_the_deadline_expires_the_run_and_lists_what_never_ran`.

### "Done" has no authority

A model saying it is finished does not finish a run. Code checks the task's acceptance: required receipts, required artifacts, no unresolved operation ([`complete`](../../crates/delego-runtime/src/engine.rs#L888)). A run that fails them is FAILED, with the failures listed: `q10_done_without_the_required_receipt_does_not_succeed`, `q10_done_without_the_required_artifact_does_not_succeed`, `q10_an_unresolved_operation_blocks_success_even_if_the_conversation_never_reached_it`.

### Tampering with the history

Every event carries a hash of its fields and of the previous event, per run. Editing, deleting, inserting or reordering rows directly in SQLite is reported at the first broken link (`crates/delego-ledger/tests/event_chain.rs`, `q21_*`). Limit: the chain is tamper-evident, not tamper-proof; code running as you can rewrite it whole (ADR-024), and deleting only the newest events is visible only through the count.

---

## 5. Who may talk to Core

Core listens on a named pipe that only your user can open (an explicit deny for the network), with a name containing 244 random bits, so another user cannot create it first; if someone did, Core refuses to start. Core accepts only Delego executables of its own installation, run by you; `ctl` and the worker check, before sending anything, that the server runs as you and is the same `delego-engine.exe`. In release builds `ctl` has no `approval decide` command and Core refuses that request: approvals are completed in a native confirmation outside the WebView (ADR-012, arrives in M3). Tests: `tests/security/main.rs` (`q09_*`, `q17_*`), `crates/delego-win/tests/pipe.rs`, `apps/engine/src/verify.rs` (the server check and its tests moved to `crates/delego-client/src/server.rs` at T3.1), `a_build_without_dev_approvals_has_no_approval_decide`.

Not automated (manual, once per release): a second user account connecting, and the genuine engine run as server by another user.

---

## 6. What to look at critically

- **The schema subset** (`crates/delego-tools/src/schema.rs`) is in-house. It refuses what it does not enforce, but MCP tools in M2 will bring schemas outside it: widen the subset or adopt a full validator then.
- **Taint** is per run, not per datum: once a run reads a model answer or tool output it is tainted. That is conservative; finer tracking is later work.
- **The worker in M1** has no real model and no real tools; development builds use a scripted model and fake tools (`dev-fakes`, your decision), banned from release builds by the architecture test.
- **The notice** for a Core that could not leave its launcher's job is decided but shows only when the window talks to Core (M3).

If any part of this is hard to follow in the code, that part should be simplified before M2.
