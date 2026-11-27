# M5 review walkthrough: generality

For Silviu, as for M1 to M4. M5 had to show that Delego is a general platform and not one workflow: a second kind of output (a table, W3) runs on the same core as the report, what the person confirms is remembered and used, a routine starts work on a schedule exactly once, and a tool from someone else's server is reviewed, called and contained like Delego's own. This walkthrough explains each of these in plain language, in the order things happen, and links every rule to the code that enforces it and the tests that prove it. Line numbers are those of 26 November 2026; the names stay valid if they move.

Read it with the code open. What to read yourself, because they are the security-critical parts M5 touched: `crates/delego-policy/src/lib.rs` (`covers_public_read`, §6.4, still waiting for your review), `crates/delego-tools/src/mcp.rs` (an MCP tool through the dispatcher), `crates/delego-tools/src/builtin/mod.rs` (`origin_for_model`, §8, 25 November) and `apps/engine/src/routines.rs` (`fire_due`, §5).

---

## 1. The words

- **Workload**: one kind of work Delego does from start to end. W1 is an evidence report, W2 publishes one, W3 is a table built from documents.
- **Skill**: what a workload's agent follows: its procedure, its tools, its limits, its output shape, and the **check by code** (the **rubric**) that judges its output when the run ends. A skill is a versioned package, pinned by digest.
- **Core crates**: the code every workload runs on alike (engine, policy, dispatcher, ledger, context builder, protocol, domain types). Nothing in them may know what a report or a table is.
- **Memory item**: one statement the person confirmed, for example "Northwind's payment terms are 30 days". A model may only **propose** one; the person **keeps**, **corrects** or **rejects** it.
- **Routine**: a task that Core starts on a schedule (every day or every week at a time, in a time zone). Each scheduled moment is a **firing**.
- **Tool server**: another program, usually on the internet, that offers tools over MCP (the Model Context Protocol), for example the Microsoft Learn documentation search.
- **Review**: the person's decision about one tool of a server: what it does (reads, writes inside Delego, or acts outside), whether it sends data off the computer, and exactly which version of it (its **digest**) was approved.
- **Taint**: a run that has read anything not written by you, a model's answer included, is tainted. What it read can never widen what it may do (security.md §3).
- **Grant**: a standing permission the person made from an approval, that lets the same action run without asking until it expires or is revoked (T5.17).

---

## 2. What M5 added, at a glance

```text
W3 (a table)            same engine, same dispatcher, same ledger; only the skill and its rubric differ   (§3)
memory                  a model proposes -> you keep it (native confirmation) -> later runs are told it  (§4)
routines                a schedule -> one firing per moment, recorded with its task in one transaction   (§5)
MCP tools               a server added -> each tool reviewed -> called through the dispatcher only       (§6)
agents, Agent Studio    agents defined in Core; skills written from a template, tried before enabled     (§7)
the audit's hardening   the lease, native confirmations for wider data, grants, several runs at once     (§7)
```

---

## 3. W3: a table on the same core

**What is different is only the skill.** W3's skill, `skills/extract-table/` (its `SKILL.md`, its manifest `delego.yaml`, its output shape `schemas/output.json`, its evals), is a package like W1's `skills/evidence-report/`. The engine, the dispatcher, the tools (`workspace.search`, `source.read`, `artifact.write`) and the ledger are the same.

**Its check by code is its own rubric.** [`judge_output`](../../crates/delego-skills/src/evals.rs#L739) picks the rubric by the skill: [`judge_table`](../../crates/delego-skills/src/evals.rs#L958) for the table, [`judge`](../../crates/delego-skills/src/evals.rs#L687) for the report. A table must have the table's shape ([`table_rows`](../../crates/delego-skills/src/evals.rs#L845): title, question, 1 to 20 declared columns of type text, number or date, rows of cells, gaps, nothing else), hold a row or a gap, and every cell must name a declared column, be written as its type says (a number like `12.50`, a date as `2026-12-31`) and cite a passage that exists and that a tool returned in this run. [`check_run`](../../crates/delego-skills/src/acceptance.rs#L67) applies it from the run's own records (`ctl run check`, "Check the run by code" on the task page).

**The core knows no workload: gate Q22.** [`check_workload_terms`](../../tests/architecture/src/lib.rs#L804) refuses the words of the workloads (report, citation, finding, evidence, table, publication, …, [`WORKLOAD_TERMS`](../../tests/architecture/src/lib.rs#L710)) in the core crates' code ([`CORE_DIRS`](../../tests/architecture/src/lib.rs#L690)). The few lines where such a word means something else are listed one by one with the reason, and a listed line that no longer exists is itself a violation, so the list stays exact.
Tests: `q22_no_workload_words_in_the_core_crates` (`tests/architecture/tests/real_workspace.rs`, line 273) passes on the real code, and `q22_rule_workload_words_in_core_code_are_refused` (`tests/architecture/src/lib.rs`, line 1128) fails on a deliberate violation.

**From the window, and live.** Assign work → Collator builds the table; its page shows the table, each cell's passage, the check and "Save a CSV copy…", which the shell writes itself after the Windows save dialog (the page never names a path, security.md §7). Tests: `w3_runs_end_to_end_through_ctl_on_every_protocol_family` (`apps/engine/tests/w3.rs`) and with the real window `t53_w3_runs_from_the_window_and_its_table_is_saved_as_csv` (`tests/integration/main.rs`, line 1427). **Live (15 November 2026)** on `deepseek-flash`: the table passed its check by code ([evidence](../milestones/evidence/M5-W3-live-deepseek-flash-anthropic-messages.json)), and you tried it from the window (T5.6).

---

## 4. Memory: kept only on your yes, told to later runs, listed in their manifest

**A model can only propose.** The tool `memory.propose` ([`MemoryPropose`](../../crates/delego-tools/src/builtin/memory.rs#L46)) records a statement with the passages it rests on, as *proposed* ([`propose_memory`](../../crates/delego-ledger/src/memory.rs#L168)). A proposal changes nothing a run is told.

**You decide, and in a release build only in the native confirmation.** Library → Memory shows each proposal with its sources. "Keep…" and "Correct…" go through the shell's native confirmation (`memory_keep`, `memory_correct`, [`shell.rs`](../../crates/delego-client/src/shell.rs#L537)), so the page alone cannot keep a fact; "Reject" needs none, since it only narrows. Core records who decided ([`keeper`](../../apps/engine/src/memory.rs#L81)) and refuses a decision on a version already corrected or rejected ([`decidable`](../../apps/engine/src/memory.rs#L89)). [`keep_memory`](../../crates/delego-ledger/src/memory.rs#L274), [`correct_memory`](../../crates/delego-ledger/src/memory.rs#L345) (a new version that supersedes the old) and [`reject_memory`](../../crates/delego-ledger/src/memory.rs#L313) are events on the workspace's chain. A kept item may expire; one whose document got a newer version goes back to "look again" and is not used until you decide.

**What a run is told.** When Core creates a run, [`pin_memory`](../../apps/engine/src/memory.rs#L224) pins every item you kept that holds now; a task can never name memory itself. [`for_run`](../../crates/delego-memory/src/lib.rs#L28) keeps only items of a data class the run could read itself, secret never, newest first. The context builder puts them in their own slot as your statement, and the run's context manifest lists each one with which run proposed it and whether that run was tainted ([`engine.rs`](../../crates/delego-runtime/src/engine.rs#L828)). Your statement taints nothing (your choice, 21 November).

Tests: `a_kept_item_reaches_the_next_w1_run_and_its_manifest_lists_it` and `a_newer_version_of_its_document_sends_a_kept_item_back_for_review` (`apps/engine/tests/memory.rs`, lines 129 and 216), `a_run_is_told_what_it_could_read_newest_first` (`crates/delego-memory/src/lib.rs`), and with the real window `t58_a_fact_is_kept_corrected_and_rejected_in_the_window_and_the_next_run_is_told_it` (`tests/integration/main.rs`, line 2415).

---

## 5. Routines: one firing per moment, exactly one task

**A routine is written, checked, then enabled by you.** Workflows → "New routine…": the agent, the task, the schedule ([`Trigger::parse`](../../apps/engine/src/schedule.rs#L80): every day or a weekday at `HH:MM`), the time zone (IANA, as `Europe/Brussels`), what to do when the PC was off, and whether to name the inbox's new files. It is checked when written, and only an agent that at most writes inside Delego (R2) may run unattended ([`above_read_only`](../../apps/engine/src/routines.rs#L384), [`check_enable`](../../apps/engine/src/routines.rs#L410)). Enabling is completed in the native confirmation (`routine_enable`, [`shell.rs`](../../crates/delego-client/src/shell.rs#L583)), which says what may run unattended and where its data may go. Every change is a new version.

**The scheduler.** Every second, [`tick`](../../apps/engine/src/routines.rs#L794) looks at each enabled routine. [`fire_due`](../../apps/engine/src/routines.rs#L621) lists the moments due since it last looked ([`instants`](../../apps/engine/src/schedule.rs#L172)) and decides each ([`decide`](../../apps/engine/src/schedule.rs#L237)): on time, late within ten minutes ([`GRACE_MS`](../../apps/engine/src/schedule.rs#L23)), or missed. A missed moment creates nothing, unless you chose "the latest once"; the page says so plainly.

**Exactly once, even if Core dies.** [`record_firing`](../../crates/delego-ledger/src/routines.rs#L643) writes the firing and, if it creates one, its task and first run in the same transaction. The firing's key is the routine, its version and the moment (`PRIMARY KEY (routine_id, version, scheduled_at)`, [`0018_routines.sql`](../../migrations/0018_routines.sql#L66)), so a second tick, or a Core restarted after a crash, finds the moment decided and writes nothing.

**What else a firing can be.** The previous task still running: `OVERLAP`, nothing created ([`routine_busy`](../../crates/delego-ledger/src/routines.rs#L838)). The agent changed since you enabled the routine: the routine is held until you look again ([`hold_routine`](../../crates/delego-ledger/src/routines.rs#L554)). Nothing new in the inbox: `NOTHING_NEW`, no task (T5.10). A failed task is tried again only as many times as you declared, as a new run of the same task, 15 minutes later ([`retry_due`](../../apps/engine/src/routines.rs#L729)).

**Daylight saving.** A time that does not exist in spring (02:30 when clocks jump to 03:00) fires once, right after the gap; a time that happens twice in autumn fires once, at the first. Time is computed by `jiff` (`docs/dependencies.md`).

Tests, gate Q14 (`tests/recovery/main.rs`, from line 839), with Core's test clock: `q14_a_firing_creates_one_task_and_duplicate_ticks_create_no_other`, `q14_core_killed_before_a_firing_is_recorded_creates_one_task_after_its_restart`, `q14_core_killed_after_a_firing_is_recorded_creates_no_second_task` (real processes killed at [the two failpoints](../../apps/engine/src/routines.rs#L700) just before and just after the firing is recorded), `q14_missed_firings_are_recorded_and_only_a_declared_catch_up_runs_once`, `q14_a_firing_while_the_previous_task_runs_creates_none`, `q14_a_time_in_the_spring_forward_gap_fires_once_after_the_gap`, `q14_a_time_repeated_by_the_fall_back_fold_fires_once_at_the_earlier`, `q14_a_failed_task_is_tried_again_as_declared_in_the_same_task`. Also `apps/engine/tests/routines.rs` (checked when written, read-only agents only, held when the agent changes, paused, inbox's new files) and with the real window `t510_a_weekly_routine_is_made_and_enabled_in_the_window_and_runs_on_the_inbox_new_file` (`tests/integration/main.rs`, line 2517). **Live (23 November 2026)**, release build: a daily routine at 23:27 fired on time, created exactly one task naming only the new inbox file, and that task passed its check (T5.10's status in the milestone).

---

## 6. A tool from another server: reviewed, called, contained

### 6.1 Adding a server

Connections → Tool servers → "Add a server…": a name and an `https://` address. Adding is completed in the native confirmation (`tool_server_add`, [`shell.rs`](../../crates/delego-client/src/shell.rs#L491)). Core asks the server for its tools first, with no database transaction open during the call ([`add`](../../apps/engine/src/toolservers.rs#L179), [`discover`](../../crates/delego-mcp/src/client.rs#L161)). The client speaks both versions of MCP seen in the wild, through Delego's own egress client (the same address rules as the models, M2). A server on this computer waits for ADR-028.

### 6.2 Reviewing each tool

A new tool is *not reviewed*: no agent can use it. "Review…" shows what the server says it does (marked as its own words, not verified) and its arguments; you choose its class (reads only, writes inside Delego, acts outside), and approving is completed in the native confirmation (`tool_review`, [`shell.rs`](../../crates/delego-client/src/shell.rs#L508)). The review fixes a digest: SHA-256 of the canonical form of the tool's name, description and argument schema ([`tool_digest`](../../crates/delego-mcp/src/lib.rs#L158)). The server's own hints (annotations) are not part of it and decide nothing. Delego also closes the schema: only the declared arguments may be sent.

### 6.3 Calling it

An approved tool becomes a tool of the dispatcher like the built-in ones ([`McpTool`](../../crates/delego-tools/src/mcp.rs#L90)): its class comes from your review, its version is the approved digest (so an approval binds the reviewed tool), and every call goes through the same check, intent, policy and record as any tool (M1). Just before sending, [`call_reviewed`](../../crates/delego-mcp/src/client.rs#L213) asks the server for its tools again and sends nothing if the tool is gone or changed since your review. The answer reaches the model as data, at most 16 KiB ([`ANSWER_MAX_BYTES`](../../crates/delego-tools/src/mcp.rs#L37)), and taints the run. A call cut off after it was sent is repeated only if it only reads; anything else is UNKNOWN, never sent again blindly (M4 §9).

### 6.4 When a search may run without asking (for your review)

A search sends its question off the computer, so in a tainted run (every run, once a model has answered) each search would ask you. Your decision of 14 November (T5.0) is one exception, in [`covers_public_read`](../../crates/delego-policy/src/lib.rs#L305), used by [`usable_grants`](../../crates/delego-policy/src/lib.rs#L320): a grant may let a read go alone without fixing its question only when the tool only reads, the grant fixes the server and the destination, and both the run's data and the grant are `PUBLIC`. Then the question can hold nothing private, and it still goes only where the grant says. A run allowed internal data asks every time.
Tests: `a_tainted_search_asks_unless_the_run_is_public_and_a_grant_fixes_the_server` (`crates/delego-tools/tests/mcp.rs`), `a_permission_for_any_question_lets_public_searches_to_that_server_run_without_asking` (`apps/engine/tests/toolservers.rs`) and the policy's own tests. **This change in `delego-policy` still waits for your review** (T5.11's status).

Tests for §6: `crates/delego-mcp/tests/client.rs` (both versions discovered, a changed tool blocked, oversized or malformed answers refused, a server that goes away or stops answering, the egress rules kept, a call cut off reported as sent), `crates/delego-tools/tests/mcp.rs` (`the_class_comes_from_the_review_never_from_annotations`, `a_tool_changed_after_its_review_is_not_called`, `a_call_cut_off_after_it_was_sent_is_unknown_unless_it_only_reads`), `apps/engine/tests/toolservers.rs`, and with the real window `t512_a_tool_server_is_added_its_tool_reviewed_and_removed_in_the_window` (`tests/integration/main.rs`, line 2134). **Live (21 November 2026)**: you added the Microsoft Learn server and reviewed its search; the agent `docs-helper` answered a public question with cited Learn pages, and its check by code confirmed every cited address came back from a search in that run ([evidence](../milestones/evidence/M5-T5.12-live-learn-deepseek-flash-anthropic-messages.json)).

---

## 7. The rest of M5, briefly

- **A run waits for its account** (T5.1, ADR-033): a refused or missing token no longer fails a publication; the run waits ("Needs an account"), and after "Enter the token…" it asks for approval again. Window test `t51_…` (line 1966).
- **Credential changes confirmed** (T5.2): every key or token written or deleted is read back before Delego says it was. Reviewed by you in `delego-win`.
- **Agents defined in Core** (T5.3): a task names an agent; Core takes its tools, texts and highest class from the agent and its skill, never from the window.
- **The lease held during a long call** (T5.15) and **several runs at once** (T5.19, at most four, [`RUNS_AT_ONCE`](../../apps/engine/src/lanes.rs#L17)): a long model call delays no other run and no cancellation (`apps/engine/tests/concurrency.rs`); the recovery suite runs with two runs in flight.
- **Native confirmation for wider data** (T5.16): adding a provider, adding an account, and a data rule that sends a class further are completed only there ([`change`](../../crates/delego-client/src/shell.rs#L697); window test `t52_…`, line 1588).
- **Standing permissions** (T5.17): made from an approval card, seen in Permissions, revoked there (`apps/engine/tests/grants.rs`, window test `t54_…`, line 1692).
- **Tools described to the model** (T5.18) and **removing a provider for good** (T5.20).
- **Skills written in Agent Studio** (T5.13): from a template, tried on a real task, enabled only after the trial passed its check; disabling a tool refuses it at once for every call. Your try (25 November) found a model adding a field the report's shape does not have: the check was right to refuse it, and now says why in plain words ([`shape_problem`](../../crates/delego-skills/src/evals.rs#L676)).

---

## 8. Found in your try: a document's path no longer reaches the model

Until 25 November, `workspace.search` and `source.read` gave the model a document's full origin, for example `file:C:\Users\<name>\Documents\q3.md`: a remote model learned your folders and Windows user name. Now [`origin_for_model`](../../crates/delego-tools/src/builtin/mod.rs#L124) gives it the file name only (`file:q3.md`), as the window already got it; the full path stays in the local record. security.md §9. Test: `a_model_is_told_a_files_name_never_its_local_path` (`crates/delego-tools/tests/builtin.rs`). It is in `delego-tools`, so it is also yours to review.

---

## 9. What is not done, and why

- **Windows CI for M5.** The month's free Actions budget was used up on 15 November; every task since was checked locally (`ci/check-all.sh`) and backed up on `wip`. The push to `main` on 1 December runs CI on a clean Windows; the gate's items "on Windows CI" are ticked only then.
- **Your weekly routine** (T5.10): enabling it in your own Delego, when you choose.
- **Your reviews**: `covers_public_read` in `delego-policy` (§6.4) and `origin_for_model` in `delego-tools` (§8).
- **Local tool servers** (on this computer) wait for ADR-028; **dependency constraints** for skills were not built, since no skill needs one.
- **Organizational knowledge** (`ideas.md` I-15) stays an idea, to decide after the M7 gate.

---

## 10. Checking it yourself

```text
cargo test -p delego-architecture-tests                                            # Q22: no workload words in core (and the rule caught on purpose)
cargo test -p delego-engine --features dev-approvals,dev-fakes --test w3           # W3 through ctl, on every protocol family
cargo test -p delego-engine --features dev-approvals,dev-fakes --test memory       # kept only on your yes, told to the next run, in its manifest
cargo test -p delego-engine --features dev-approvals,dev-fakes,failpoints --test recovery q14_   # Q14: one task per firing, Core killed included
cargo test -p delego-tools --test mcp                                              # MCP tools: class from the review, changed tools, public reads
cargo test -p delego-mcp --test client                                             # the MCP client against its fake server
bash ci/recovery-suite.sh 20                                                       # crashes at every point, two runs in flight, Q14, 20 times
bash ci/network-suite.sh 20                                                        # sockets, TLS, MCP, 20 times
bash ci/ui-suite.sh 20                                                             # every window test, 20 times (opens the window)
```
