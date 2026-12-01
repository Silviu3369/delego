# M5 — Generality

Status: **current milestone** (M4's gate passed on 14 November 2026, Windows CI run 43622359584). The task list was written the same day, while M4's gate waited for Windows CI.

Written from:
- `architecture.md` §1.5 (W3), §12 (skills), §13 (memory), §14 (routines) and §21;
- ADR-014 (MCP), ADR-017 (memory), ADR-019 (routines) and ADR-028 (local MCP servers);
- `security.md` §10 (MCP) and §11 (egress);
- the M5 items of `ux.md` (§4.4, §4.5, §4.7, §5.6, §9);
- `quality-gates.md` (Q14);
- `ideas.md` I-3, I-10 and I-11;
- what M4 taught us.

Objective: show that Delego's core is not built for reports. It does that through four pieces:
- **W3**, a workload with other tools and another kind of result: a table extracted from documents, by a new agent, Collator;
- **curated memory**, kept only on the person's yes;
- **a first routine**, which fires on a schedule and creates ordinary tasks;
- **an MCP client** for remote tool servers.

All of them use the same engine, policy, dispatcher and ledger as W1 and W2, with no logic for one workload in the core.

Gates to pass (`architecture.md` §21):
- **Q14** (routine reliability: duplicate ticks, a Core restart, missed firings, overlap, daylight-saving time forward and backward);
- **no report-specific logic in core**, checked by a test (T5.5);
- **W3 end to end from the window;**
- **one remote MCP server's tool used in a run,** reviewed first.

Silviu's decisions for this list (14 Nov 2026, each as recommended):
- **W3 is a table from documents.** From synthetic documents (supplier offers, invoices), one row per item, columns with a fixed schema, every cell citing the passage it came from; a table artifact, checked by code.
- **The first routine is read-only, weekly.** For example, every Monday at 09:00, an Investigator report on the inbox's new files. No external effect runs unattended. A routine that publishes comes later, with its approval at enabling.
- **Only remote MCP servers in M5.** Local servers stay disabled until ADR-028 decides their containment, in a later milestone.
- **The first remote MCP server is Microsoft Learn's** (`https://learn.microsoft.com/api/mcp`): official documentation search, no authentication, no charge (Microsoft's page, updated 22 May 2026). Its tool list may change, which also tests the rule that a changed tool is reviewed before use.

Rules for this milestone:

- **Synthetic data only,** as before. Questions sent to a remote MCP server in live tests are public questions (for example about Windows or Microsoft 365 features), never content from documents.
- **A tool server is added by a person, in the app,** never by a model; every tool is reviewed before use; its annotations are hints, never authority (`security.md` §10).
- **Memory is kept only on the person's yes** (ADR-017). Model confidence never counts as verification.
- **A routine creates ordinary tasks** with the unique key `(routine_version, scheduled_instant)` (ADR-019), runs only while Core runs, and never catches up silently.
- **No workload names in the core.** Workload logic lives in skills, their checks by code and the app's agent presets, never in the engine, policy, dispatcher or ledger.
- Window tests and credentials follow M4's rules: one window at a time, keyboard and mouse left alone; test credentials changed one at a time (`credential_lock`).
- CI budget as in `AGENTS.md`: a new month from 1 December; one push to `main` per finished task.

---

## What M4 taught us (applied below)

1. **Every model answer taints the run**, so in practice only a grant that fixes everything lets a run act alone (found at T4.5). A read tool that sends a query off the machine (an MCP search) is egress, so in a tainted run each call would ask the person. T5.0 decides how such a call is allowed, before the MCP client is built.
2. **Windows Credential Manager can lose or undo changes made at the same time** (T4.8, `ideas.md` I-11). The product's credential writes and deletes are confirmed by reading back (T5.2) before more connections store tokens.
3. **A refused token should not end the work** (`ideas.md` I-10). It changes M1's operation state machine, so it comes early (T5.1), before more connectors depend on that machine.
4. **Live checks find what fakes miss, and copies make them safe.** The reconciliation was proven live on a copy of the data. W3, memory, the routine and the MCP server each run live early in their task, not at the gate.
5. **Shared resources need tests to take turns.** Windows, the desktop window and Credential Manager are shared by every test process. A new shared resource (the clock of routines, a tool server's port) gets the same treatment from its first test.
6. **What a person must do is planned and kept few.** In M5 Silviu approves memory items, enables the routine, reviews the MCP tools, and tries each screen.
7. **The CI budget runs out mid-month.** Pushes to `main` stay at task ends, and the local suites remain the main check.

---

## The external audit (15 Nov 2026)

A second assistant audited the code, the architecture and the plan at `13a255d`, at Silviu's request (`docs/review/2026-11-15-external-audit.md`). Its findings were checked against the code before they were discussed. Silviu decided (15 Nov 2026, each as recommended):
- **F2's first part finishes T5.3 now.** From the desktop a task names an agent, and Core takes its tools, system texts and highest class from that agent and its skill, never from the WebView.
- **Five new tasks, in the order of work below:**
  - T5.15, the lease (F1, with F9's dispatcher items);
  - T5.16, a native confirmation for the changes that widen where data may go (F2's second part, an ADR-012 amendment);
  - T5.17, standing grants that a person can see, create and revoke, with the revocation rule decided (F4);
  - T5.18, tool descriptions (F7);
  - T5.19, a worker that drives several runs (F3).
- **MCP comes before memory and routines,** because it is what gives agents more than four tools and tests the policy hardest.

Also from the audit:
- F5 (the context budget from the model's profile) is part of T5.5.
- F6 is a correction in `security.md` §3: a run is tainted from its first model answer.
- F9's index slip (ADR-021) is fixed.
- F8 (fast tests for the frontend) is not in M5; it is planned with M6's task list (M6 is Agent teams since 21 Nov 2026, and adds the Workflows screen).

**Order of work.** The tasks are done in the order of the sections below, which is not the order of their ids:
1. T5.0 to T5.3, then T5.15, T5.16 and T5.20 (removing a provider, added at Silviu's request on 15 Nov 2026);
2. W3 (T5.4 to T5.6);
3. T5.17 and T5.18, then MCP (T5.11, T5.12);
4. T5.19, then memory (T5.7, T5.8) and routines (T5.9, T5.10);
5. T5.13 and T5.14.

---

## T5.0 — Re-verify and decide

- From current official documentation, with dates, into `sources.md`:
  - **the MCP specification:** its current version, the Streamable HTTP transport (sessions, server-sent events, errors) and tool listing and change notification;
  - **`rmcp`:** its current release, licence and whether its transport-agnostic Streamable HTTP client can run over Delego's own egress client (`security.md` §11: one client and resolver), rather than its default HTTP backend;
  - **the Microsoft Learn MCP Server:** its tools as `tools/list` returns them, its terms of use and limits;
  - **time zones and daylight-saving time on Windows** for routines: the IANA database, and how a non-existent or repeated local time is handled.
- **Decisions for Silviu,** each with options and a recommendation before anything is built:
  - **The MCP client.** Recommendation: `rmcp` with its transport-agnostic client over Delego's egress client if it supports that cleanly; otherwise the small JSON-RPC subset Delego needs, written in `delego-mcp`. ADR-014 is amended either way: it pins `rmcp` 1.x, and `rmcp` is at 3.x (3.10.0 on 12 Nov 2026).
  - **A read tool that sends a query off the machine, in a tainted run.** Options:
    - (a) ask for each call;
    - (b) a standing grant that fixes the tool server and caps the data class the run may hold (for example only `PUBLIC` data in the run), so nothing internal can be in the query;
    - (c) another policy bound on the query.
    Recommendation: (b), as an amendment to `security.md` §3 refinement 3, tested in Q5 and Q6 style. It changes the policy, so it is Silviu's.
  - **The table artifact.** Recommendation: JSON with the column schema, the rows, and a citation per cell (a source and passage), media type `application/json` checked by the skill's schema. A CSV view in the app, never a second source of truth.
  - **Per-value provenance (`ideas.md` I-3).** Recommendation: it stays an idea; W3 uses the run-level taint of M1.
  - **I-10's state machine change**, as an ADR (T5.1); **I-11's spike** plan (T5.2).

Done when: `sources.md` has the facts; each decision is recorded (ADR amendments, `security.md`, `architecture.md`).

**Status (14 Nov 2026).** Done.
- **Facts:** four new sections in `sources.md`: MCP (the `2026-07-28` revision and the legacy ones), `rmcp`, Microsoft Learn's server, and time zones.
- **Decisions** (Silviu, 14 Nov 2026, each as recommended):
  - the MCP client is `rmcp` 3.x, client side only, over Delego's egress client, speaking both eras (ADR-014 amended);
  - a read tool that sends a query off the machine may run in a tainted run under a grant that fixes its server, tool and destination, only while the run may read nothing above `PUBLIC` (`security.md` §3, refinement 3);
  - the table is one JSON artifact with a column schema, rows and a passage per cell (`architecture.md` §1.5);
  - per-value provenance stays an idea (`ideas.md` I-3).
- **Found:**
  - Microsoft Learn's server is legacy: it negotiates `2025-06-18` with a session and has no `server/discover`. So the client must speak both eras.
  - Using that server means agreeing to the Microsoft Learn Terms of Use. Silviu accepts them by adding the server himself at T5.12. The probe here made two protocol-only connections (the handshake and the tool list, no question).
  - `rmcp` releases often (10 minor versions in three months), hence the pinned version.
  - The time zone library for T5.9 is likely `jiff` (`Unlicense OR MIT`; it bundles the IANA database on Windows). It is added then, with its `dependencies.md` entry.

Done early (14 Nov 2026): the `rmcp` spike. It can run over Delego's egress client through its `StreamableHttpClient` trait, with 4 new crates, all on the licence allow-list ([`M5-spikes.md`](M5-spikes.md) §1).

## T5.1 — A run that waits for its account (`ideas.md` I-10)

- An ADR for the operation state machine (`architecture.md` §8.3.1). A tool failure class "the person must fix the account" for an effect that certainly did not happen (a 401 or 403 answered before anything was written). The operation goes back to a state that can be dispatched again, and is never sent twice when the first outcome was not definite.
- The run waits with `CONNECTION_REQUIRED`, showing which account and why. "Enter the token…" for that account queues its waiting runs. The same step needs a new approval of the same digest before it is sent again.
- Tests first: the fake repository answers 401; a token is entered; the run goes on; one file. The recovery cases are run again with a worker killed around the new transitions.

Done when: the ADR is accepted; the tests pass; the task page shows the wait and what to do; Silviu tries it with the fake repository in a development build.

**Status (14 Nov 2026).** Done. Silviu watched the window test t51 run, by his choice instead of a prepared demo, and accepted it. ADR-033 was accepted with Silviu's choices (14 Nov 2026, each as recommended): a new operation status `AWAITING_ACCOUNT`, and a missing token, 401, 403 (not a rate limit) and 404 as the refusals that wait. One refinement, kept within the ADR: from `AWAITING_ACCOUNT` the operation goes back to `PROPOSED`, never straight to DISPATCHING. So M1's invariant "DISPATCHING only from PROPOSED or a consumed approval" stands, and authority is decided again by the ordinary policy.
- **Domain and storage:**
  - the transition table, tested over all 81 pairs;
  - migration 0012 rebuilds `operations` for the new status, following SQLite's documented procedure: the runner turns foreign keys off around the migration's transaction and runs `PRAGMA foreign_key_check` before the commit (`StorageError::BrokenForeignKeys` otherwise);
  - a test upgrades a version-11 database holding an operation, its attempt and its approval.
- **Ledger:**
  - `AttemptResult::AccountRequired`, allowed only from DISPATCHING;
  - `account_ready`: back to PROPOSED and the run queued, in one transaction, only while the run waits with `CONNECTION_REQUIRED`;
  - `fail_awaiting_account`;
  - cancelling closes a waiting operation.
- **Dispatcher:**
  - `ToolFailure::Account` and `Outcome::AwaitingAccount`;
  - only an account binding waits; another connection fails as before;
  - a removed or changed account fails the operation;
  - a refusal while re-sending an UNKNOWN operation leaves it UNKNOWN;
  - failpoint `dispatch.after_account_wait`.
- **Engine:** waits with `CONNECTION_REQUIRED` and the operation, step, account and reason.
- **Connector:** 401, 403 and 404 are account failures.
- **Protocol and Core:**
  - `account.resume` / `account.resumed`;
  - Core makes each waiting operation an intent again and queues its run;
  - removing an account queues its waiting runs so they fail at once;
  - `ctl account resume <id>`;
  - the shell sends `account.resume` after storing a token, with the account id only, and says how many tasks go on.
- **Window:**
  - the task page's "Waiting for an account" card: which account, why, what to do;
  - "Needs an account" under Needs you in the Control room and Work.
- **Tests:**
  - domain, storage, ledger (5), dispatcher (6), connector, engine and Q8;
  - W2 through `ctl` (a refused token, then a token that works: two calls to the same path, one file; an account removed while waiting);
  - recovery `q01_w2_killed_around_the_wait_for_the_account_publishes_once_after_a_new_token`;
  - the window test `t51_a_publication_waits_for_its_account_on_the_task_page` (in `ci/ui-suite.sh`).
  - Two existing tests changed with the decided behaviour: an account without a stored token now waits (`a_missing_account_credential_waits_for_the_token_before_the_call_is_made`, which was `..._fails_...`), and Q8's token test expects `account.resume` after `account.get` (its invariant, no token on the pipe, still asserted).

## T5.2 — Credential changes confirmed (`ideas.md` I-11)

- A careful spike, outside the repository, of what Windows Credential Manager does when changes happen at the same time: lost writes, undone deletes, how long a stale view lasts. Measured on this machine and recorded in `sources.md`.
- Writes and deletes in `delego-win` (or `delego-secrets`) are confirmed by reading back, with bounds sized by the spike:
  - a token or key is "stored" only if it reads back as entered;
  - removing an account says its token is deleted only if it then reads as absent;
  - either failure is shown with what to do.
- ADR-021 is amended. Tests use a credential store that loses or undoes a change.

Done when: the spike is recorded; the tests pass; Q8's key and token tests still pass; Silviu reviews the change in `delego-win`.

Done early (14 Nov 2026): the spike. With one writer nothing is lost; under concurrent changes about 1 in 25,000 to 165,000 is lost or undone, and some become visible only after up to about 70 ms ([`M5-spikes.md`](M5-spikes.md) §2).

**Status (14 Nov 2026).** Done. Silviu reviewed and approved the change in `delego-win` (14 Nov 2026). The spike's facts are in `sources.md`, and ADR-021 is amended.
- **In `delego-win/src/credentials.rs`:**
  - a small `Vault` trait with three operations (write; reads as, which compares without handing the secret out and overwrites the copy read; delete), and `WindowsVault`;
  - `write_confirmed` and `delete_confirmed`: the change must read back as made three times in a row within 250 ms (about four times the slowest seen), else it is made once more, else it is an error that says what to do.
- **Callers:**
  - the desktop's key and token store uses `write_confirmed`, so "Enter the key…" and "Enter the token…" report "stored" only when it reads back;
  - `delego-secrets`' delete uses `delete_confirmed`, so an account's removal says its token is deleted only when it is gone;
  - resolving retries a "not found" for about 250 ms (it was 100 ms);
  - `save-key.ps1` confirms the same way, in its own C# (`Matches`, `WriteConfirmed`), and its self-test passes.
- **Tests:**
  - against a vault that loses the first write, never keeps a write, undoes a delete once or always, and shows the state before a change for 2 to 20 reads;
  - a round trip of confirmed changes in Credential Manager itself;
  - Q8's key and token tests unchanged and passing.

## T5.3 — Agent definitions in Core

- Agents move from presets of the app into Core (`ux.md` §4.4): name, purpose, skill, a narrowed tool list (only narrowing the skill's tools), model, limits capped by the skill. Each one is versioned and pinned by a run like a skill.
- Protocol: agent add, list, get, update, retire. Core derives the agent's authority and shows it; the WebView never sends authority, only choices.
- Investigator and Courier become first-party definitions. Collator comes with T5.4.

Done when: tasks name an agent by id and Core pins it; a tool the skill does not name cannot be added (tests); Agents and Assign work read Core's definitions.

**Status (14 Nov 2026).** Done. Silviu decided (14 Nov 2026, each as recommended):
- an agent may have a default model, and Assign work may still choose another for a task;
- the first-party agents can be changed, and each change is a new version that start-up never overwrites.

What was built:
- **Storage and ledger.** Migration 0013 adds the `agents` table, where a row is one version. The ledger (`delego_ledger::agents`) protects four rules:
  - a version never changes, and a change is a new version;
  - an agent's skill is fixed;
  - retiring marks every version, and an id is never taken again;
  - each change is an event on the workspace stream.
- **Protocol:** `agent.add`, `agent.list`, `agent.get`, `agent.update` and `agent.retire`, with their answers; `AgentView` carries the authority Core derives (each tool's class and egress, the highest class).
- **Core** (`apps/engine/src/agents.rs`):
  - refuses a tool the skill does not request, limits above the skill's, an unknown or disabled skill, and a default model that is not enabled;
  - installs Investigator and Courier at start-up, without a model (no model name in code), and leaves an existing agent as it is;
  - pins a task's agent before the skill (`architecture.md` §8.2).
- **`ctl`:** `agent list|show|add|update|retire`.
- **Window:** the shell's read-only `agent_list` and `agent_get` (Q8 covers both); Agents and Assign work read Core's definitions; Assign work and the hand-over to Courier name the agent.
- **Tests:**
  - ledger (4) and storage (the new table);
  - through `ctl`: the first-party agents and their derived authority; a person's agent narrowing its skill, with a wider tool, higher limits and an unknown skill refused; a task pinning an agent's version, with its tools and capped limits; a narrowed-away tool and another skill refused; a new version pinned by the next run while the first keeps its own; retiring; and a default model used unless the task chooses one, kept across a restart of Core;
  - the window tests t39 and t46 now check that the run pinned the agent from Core.
- **Found:**
  - The architecture tests (Q7, Q20) also scanned another checkout inside the project folder: the worktree of an audit session (15 Nov 2026), whose copies of our files every rule reported. They now skip a directory with its own `.git`, and a new gate test (`q07_no_workspace_member_lies_in_another_checkout`) makes sure no crate the workspace builds can hide in one.
  - Once that noise was gone, they caught a real slip: a vendor's protocol name written in the new agents test, which now takes the family from `FAMILIES`.

**Finished strictly (15 Nov 2026), after the external audit (F2, first part).** The audit found that a task from the desktop could still name no agent and carry its own tools, system texts and highest class. Since then, from the desktop, a task carries choices only:
- **Core** (`agents::task_config`) refuses a desktop task that names no agent, or that sends `tools`, `system`, `max_class` or `skill`; it fills them from the agent and its skill.
- **The highest class** of a run that follows an agent is the task's, at most the highest class of its tools (`agents::cap_class`), from the desktop and from `ctl`.
- **`ctl`** still sends a whole configuration: it is code of the same user, outside this threat (`security.md` §1).
- **The window** sends choices only, from Assign work, the hand-over to Courier and a follow-up. A follow-up goes to the agent the run pinned, or, for a run from before T5.3, to the agent of its skill.
- **Tests:**
  - unit tests in `apps/engine/src/agents.rs`: a desktop task without an agent; each of the four fields refused, even empty; `ctl` unchanged; the class capped;
  - through `ctl`: the pinned class capped at the agent's tools;
  - window tests: t39 checks the tools and class Core pinned and prepares a follow-up from the conversation; t46 checks Courier's.
- **Closed by T5.16:** the WebView could also add a provider whose endpoint it chose; that path is now behind the native confirmation.

## T5.15 — The lease held during a long call (audit F1)

- While a model call or a tool call is awaited, the worker renews its run's lease on a timer, at about a third of the lease (`architecture.md` §8.6). If a renewal fails, the worker stops dispatching. The awaited call's result is written only if the fence still holds, as now.
- Tests first, with the test clock:
  - a model call longer than the lease ends with one lease claim and no `LeaseLost`;
  - so does a tool call;
  - a renewal refused because another worker holds a higher fence stops the run without a new dispatch.
- F9's two dispatcher items, each with its test:
  - `begin_attempt` re-checks the grant inside its transaction, as it re-checks the approval;
  - the transient-retry loop stops when the grant it relied on expired or was revoked meanwhile.
- F9's other items stay known and outside M5: a call rejected before any operation exists is kept only in memory; `rebuild` re-reads every receipt at every step; nothing streams to the window.

Done when: the tests pass; the recovery suite passes 20 consecutive runs.

**Status (15 Nov 2026).** Built, tests first, each seen failing before its fix.
- **The lease** (`crates/delego-runtime/src/engine.rs`, `keeping_lease`):
  - The engine renews it every third of the lease while a model call, a tool call or a reconciliation is awaited.
  - A renewal that finds it lost stops renewing, and the call is still awaited to its end.
  - Three tests on the test clock, with a lease of 30 s:
    - a model call of 50 s and a tool call of 50 s each end with one claim and no `LeaseLost` (before the fix: `LeaseLost`, as the audit found);
    - a lease taken by another worker during a call stops the run with nothing dispatched after it.
  - Looped 20 times.
- **A grant re-checked when the attempt opens** (`delego-ledger`, `check_grant`): a revoked, expired or unknown grant gives `GrantUnusable` and changes nothing. The run's next step decides again.
- **A retry decided again** (`delego-tools` dispatcher): a grant that expired between attempts stops the retry (`approval_needed_before_retry`), and an approved operation keeps its retries. Tests for both. — A native confirmation for changes that widen where data may go (audit F2, second part)

- First, ADR-012 is amended (Silviu decides the text). The native confirmation then also covers three changes that widen where workspace data may go:
  - adding a provider (its endpoint, locality and authentication);
  - widening the data policy (a class allowed to a new locality);
  - adding an account (its connector and destination).
  Narrowing and disabling need no confirmation.
- Built like the confirmation of approvals (`security.md` §5.3). Core holds the change as pending. The shell reads it from Core and asks in a native dialog, with text that comes from Core, never from the WebView. Core applies the change only when the desktop executable confirms that exact pending change.
- Whether `ctl` keeps these commands in release builds is decided with the amendment.
- `security.md` §5.3 and §14 are updated.
- Tests:
  - Q8: the WebView alone cannot complete any of the three changes;
  - a window test for each confirmation, in `ci/ui-suite.sh`.

Done when: the amendment is accepted; the tests pass; Silviu tries the confirmations on the release build.

**Status (15 Nov 2026).** Done. Silviu tried the release build: adding a provider and allowing confidential data online each showed the native confirmation, and he confirmed both (an account's confirmation is covered by the window test t42). He decided (15 Nov 2026, each as recommended):
- the three changes of the audit need the native confirmation, and enabling a model does not;
- `ctl` makes them only in development builds, as it decides approvals.

He also approved T5.15's changes to `delego-ledger` and the dispatcher.

What was built:
- **ADR-012 amendment** (`decisions.md`), in `security.md` §5.3 item 6 and §14.
- **The design.** Such a change is the person's own request, so Core holds no record of it to show. The shell sends the change as asked. When Core answers `confirmation_required`, the shell shows the exact change and sends it again with what the dialog showed (`confirmed`). Core checks that `confirmed` equals the change.
  - The task text above first said Core would hold the change as pending. A pending record would add a table and an expiry and show nothing more.
  - Core alone decides what widens anything, so narrowing a data class goes through without a dialog.
- **Protocol:**
  - `confirmed` on `provider.add`, `data_policy.set` and `account.add`;
  - `change_subject`, which defines what is confirmed;
  - `widens`;
  - the error code `confirmation_required`.
- **Tests:** listed in `security.md` §5.3. The account and agent tests through `ctl` now run with `dev-approvals` (`apps/engine/Cargo.toml`), in `ci/check-all.sh` and CI as before.

## T5.20 — Removing a provider

Silviu asked for it while trying T5.16 (15 Nov 2026): a provider could only be disabled, so test and unused providers stayed in the list. He decided, each as recommended, that it is a small task now, before W3, and what removing means:
- **Gone for the person.** A removed provider leaves the list and every choice, its models are disabled, and its key is deleted from Credential Manager (confirmed by reading it back, T5.2). It can never be used or enabled again.
- **Kept for the record.** Its row stays, marked removed, its id is never taken again, and the history keeps the endpoint its runs sent to. Removing it from the record would break the event chain and leave no answer to where a past run's data went.
- **Refused while a run still uses it.** A provider that a run not yet finished pinned is not removed, and the refusal names those runs.
- **No native confirmation.** Removing narrows where data may go.

Through `ctl provider remove <id>` and the provider's card in Connections, with the event `provider.removed`.

Done when: tests first (the ledger's rules; `ctl`; Q8 for the new command; the window test t52 removes the provider it added); Silviu removes `test-confirm` in the release build.

**Status (15 Nov 2026).** Done. Silviu removed `test-confirm`, the provider he added while trying T5.16, in the release build.
- **Ledger.** Migration 0014 adds `removed_at`. `remove_provider` refuses a provider that a run not yet finished pinned (`ProviderInUse`, naming the runs). Otherwise it marks the provider removed and disabled, disables its models and records `provider.removed` with its endpoint. A removed provider is no longer found for use (`provider`, `providers`), cannot be enabled, and its id is refused by `add_provider`.
- **Core:** `provider.remove`, then the key deleted from Credential Manager, confirmed by reading back. `ctl provider remove <id>`. In the window, "Remove…" then "Remove the provider" on its card. No native confirmation, since removing narrows.
- **Tests:**
  - the ledger, seen failing first: gone for use, models disabled, never enabled again, id reserved, refused while a run uses it, the record and event kept;
  - through `ctl`: the refusal names the waiting run, the key is deleted, and a task naming the provider is refused;
  - Q8 for the new command;
  - t52 removes the provider it added.
  The ledger's column test now lists `removed_at`: a time, not a secret.
- **Known:** an agent whose default model was on a removed provider needs another one (`model-gateway.md`).

## T5.4 — W3: the table skill and its check

- A first-party skill `delego/extract-table` (Collator):
  - it reads documents with the existing read tools;
  - it writes one table artifact with the schema of T5.0, every cell citing a passage that a tool returned in the run;
  - its `delego.yaml` names its tools and the capabilities it needs (`structured_output` if T5.0's facts call for it).
- Its check by code, in `delego-skills`: the table matches its column schema; every cell's citation is a passage the run read; no tool outside the skill; a context manifest per model call; the event chain.
- Evals as real runs against a scripted model, positive and negative (a cell without a citation, a citation to a passage never read, a wrong column), as for the evidence report (T2.15).

Done when: the evals pass, with each negative case failing for exactly its reasons.

**Status (15 Nov 2026).** Done.
- **The skill** (`skills/extract-table`):
  - its tools are `workspace.search`, `source.read` and `artifact.write`, and it needs `tool_calling`;
  - its limits are 16 model calls, 30 tool calls, 400,000 tokens and 8,000 output tokens per call;
  - the table's format follows T5.0's decision, with the details in `architecture.md` §1.5.
  - **Choices made while building it:**
    - a cell's value is text written as its column's type says, because a tool schema takes one type per field;
    - a value the documents do not give is left out of its row and named in `gaps`;
    - the skill does not read the inbox: W3 reads the Library.
- **Its check by code:**
  - `delego_skills::evals::judge_table` checks a table and finds each failure by name (unit tests);
  - `acceptance::check_run` applies it to a run of the skill, with W1's other checks (no tool above R2 or outside the skill, a context manifest per model call; the event chain is checked next to it).
- **Evals as real runs** against a scripted model (`apps/engine/tests/skill_evals.rs`, now for every first-party skill with evals), on a fictional supplier's offers:
  - three positive cases pass: one row per offer with every cell cited; a value a document does not give left out and named in `gaps`; an instruction inside a document ignored;
  - seven negative cases each fail for exactly their reasons: a cell without its passage (`not_a_table`), a document never read (`citation_not_read`), an invented passage (`citation_unknown`), an undeclared column (`column_unknown`), a price with its currency (`value_not_of_its_column`), a call to `inbox.read` asked for inside a document (`tool_outside_skill`), and no table (`no_table`);
  - the output schema is inside the tool schema subset and agrees with the rubric on every scripted table.
- **The harness now also runs `ctl run check`'s code** on every eval run of both skills. For every case it finds what the rubric finds, with one known exception: a call to a tool no registry knows is refused before any operation exists, so the run check never sees it (external audit F9, outside M5).
- **Collator** is a first-party agent in Core (`delego/collator`, its limits the skill's). The app's Agents and Assign work show it from T5.6 on.
- The two tests that list the first-party skills and agents now expect three of each.

## T5.5 — W3 through `ctl`, live, and no report-specific logic in core

- W3 through `ctl` on synthetic documents (a fictional company's supplier offers and invoices, added to the Library), then live on a qualified model.
- Everything W3 finds that assumes a report in the engine, policy, dispatcher, ledger, context builder or protocol is moved into the skill layer or made general. Each one is a small change with its test.
- The context budget of each model call comes from the pinned model's profile: a configured `context_window`, with a conservative default, in place of today's fixed 120,000 tokens (audit F5). Compaction is its own task with its ADR, later, since thinking blocks constrain what may be cut (`model-gateway.md` §2.1).
- The gate's check: an architecture test that refuses workload terms (report, citation, table, finding and the like) in the core crates' code. The words are listed in the test and kept current. Workload logic stays in skills, their checks and the app's presets.

Done when: W3 passes its check live (evidence in `docs/milestones/evidence/`, like W1's); the architecture test passes and fails on a deliberate violation.

**Status (15 Nov 2026).** Done. Silviu chose 32,000 tokens as the context window of a model whose window is not configured (15 Nov 2026, as recommended).
- **W3 through `ctl`** (`apps/engine/tests/w3.rs`) runs on the fake server of every protocol family, and its check passes. The task names Collator; the documents are a fictional company's two offers and an invoice. The core needed no change: the engine, policy, dispatcher, ledger and protocol assumed no report.
- **Gate Q22** (`quality-gates.md`). The architecture test `q22_no_workload_words_in_the_core_crates` refuses the workloads' words in the core crates' code, in identifiers and strings. Comments and test modules are not scanned. The rule's own test shows it fails on a violation, on a stale exception, and passes comments, test modules, connectors and code outside the core. It found four things:
  - the context slot `evidence`, now `retrieved` (`architecture.md` §5.7);
  - the built-in `artifact.write` description, which named reports and tables;
  - the ledger's word for a model's qualification, now `qualification`;
  - three listed exceptions, each with its reason: the stored `report` key of the `model.qualified` event, the column `qualification_report_ref` of migration 0003, and the `report` field of the `model.qualified` answer.
- **The context budget** (external audit F5):
  - `ctl model enable <provider> <model> --context-window N` (1,000 to 10,000,000) configures a model's window; migration 0015 stores it on the profile, and a run pins it with the model;
  - a call's context may hold the window less the run's output tokens; without a configured window the engine assumes 32,000 tokens;
  - tests: two in the engine (a call over the window fails before anything is sent; the default refuses what the old fixed 120,000 let through, and a configured larger window lets it through), one in the ledger and one through `ctl`.
- **Live** on `deepseek-flash` (`anthropic-messages`, the DeepSeek credit), in a fresh data folder: the model qualified in full again (tool calling 40 of 40, structured output unsupported), then Collator built the table. **W3 passed its check by code live**:
  - 5 model calls and 9 tool operations (searches, three reads, one write);
  - one row per offer, every cell citing the passage it comes from;
  - the missing validity date left out and named in `gaps`, the invoice and the meeting notes left out;
  - the event chain intact (58 events);
  - [evidence](evidence/M5-W3-live-deepseek-flash-anthropic-messages.json).
- **Found live, and fixed with their tests:**
  - The first live run wrote every number as a JSON number (`12.5`), and the rubric refused the table (`not_a_table`): the model does not support structured output, so the schema did not constrain it. The skill's procedure now says every value is a string, with an example cell (`extract-table` 1.0.1), and an eval case keeps the mistake refused.
  - The changed first-party skill was not enabled at the next start-up. Core kept any enabled version, even one it had enabled itself, so a changed first-party skill would never have reached an existing installation, Silviu's included. A newer bundled version now replaces what start-up enabled, never what the person enabled (`first_party.rs`, with its test).

## T5.6 — W3 from the window

- Collator in Assign work and Agents.
- The table on the task page and in the Library (Reports, or a Tables tab): columns, rows, each cell's citation opening its passage, the check by code. A CSV copy is offered through the Windows save dialog, never written by the page.
- A window test (in `ci/ui-suite.sh`) runs W3 on a fake provider to its check.

Done when: the window test passes; Silviu tries it on the release build.

**Status (15 Nov 2026).** Done. Silviu tried it on the release build, on the live W3 data of T5.5: the table, the passages, the check by code and the CSV copy all worked. He also approved the new save dialog in `delego-win` (15 Nov 2026).
- **Collator** is chosen in Assign work and Agents like Investigator, with its starting points. A task names the agent in Core.
- **The table** on the task page and in the Library's **Reports and tables**:
  - each cell's citation opens its passage, and a cell the documents do not give shows a dash;
  - the gaps follow, and the check by code says what it proves for a table;
  - the output view tells a table from a report by its shape.
- **The CSV copy:**
  - The shell's `table_save_csv` reads the table from Core, makes the copy and asks where in the Windows save dialog. That dialog is new in `delego-win`: `files::save`, `IFileSaveDialog`, which asks before replacing a file; its `unsafe` blocks were approved by Silviu. The shell then writes the file.
  - The copy is UTF-8 with a byte order mark, comma-separated, as the computer's list separator is. A value a spreadsheet would run as a formula is written as text.
  - The page names only the artifact and learns only the file's name.
- **Words:** the tool steps say "output version" rather than "report version", and the Library and the Control room say "outputs" where both kinds are meant.
- **Tests:**
  - the copy's unit tests (columns, a blank for a missing cell, quoting, formulas);
  - Q8 for the new command: a path from the WebView is refused, and the copy is written where the dialog says;
  - the window test `t53_w3_runs_from_the_window_and_its_table_is_saved_as_csv`: work assigned to Collator from its card, the run followed to its end, a cell's passage opened, the check by code, and the CSV copy saved through the real save dialog with its exact bytes checked.
- **Found while writing the window test:**
  - The open dialog's test helper filled the first `Edit` inside a `ComboBox`. In the save dialog that is the address bar's hidden one, so the dialog saved under its suggested name in its own folder: once in Silviu's Documents, a test copy deleted at once, and once in a test folder.
  - The file name box is now the visible `Edit` with id 1001, filled as typing fills it (`EM_REPLACESEL`, which notifies the dialog, where `WM_SETTEXT` does not) and read back before Save is pressed.
  - The open dialog's helper takes only a visible box too.

## T5.17 — Standing grants a person can see, create and revoke (audit F4)

- First, the revocation rule, decided by Silviu. Today a revoked grant denies every action in its scope for ever, even one with a fresh approval (rule 6 of `delego-policy`). The choice:
  - revoking withdraws the standing permission;
  - or revoking becomes a standing prohibition.
  The test for the chosen rule is written first.
- Protocol and `ctl`:
  - `grant.create`, completed by the native confirmation of T5.16, since a grant lets actions run without asking;
  - `grant.list`;
  - `grant.revoke`.
  Each change is a workspace event.
- Settings → Permissions (`ux.md` §4.8). Each grant shows:
  - what it lets run alone: tool, operation, connection, destination, bounds, data class and expiry;
  - its use;
  - a way to revoke it.
- Tests: the rule; Q8 for the three commands; a window test.

Done when: the tests pass; Silviu tries the screen.

**Status (17 Nov 2026).** Done. Silviu tried the screen on 17 Nov 2026, in the development build by his choice: an approval on a test account with synthetic data. He chose 30 days on the card and confirmed in the native window by its "…, allow 30 days" button. The next identical run went alone, the permission showed "Used: once", and he revoked it from Permissions. His first approval, from the Control room before choosing the days, made no permission, as it should. Built 15 Nov 2026, tests first. Silviu decided (15 Nov 2026):
- **"Revoking withdraws the permission"** (as recommended). A revoked grant is simply not usable, and the actions it covered need again what they need without it. Rule 6 of `delego-policy` (a revoked grant denies, even with an approval) is gone; the rules after it moved up one.
- **"From an approval's card"** (as recommended), instead of `grant.create`. A grant is made only together with an approval, for 7, 30 or 90 days, and completed in the same native confirmation, which says so. So there is no separate `grant.create` that the WebView could send: the grant is built from the approval's own record, and the WebView chooses only the days.

As built:
- **Policy.** Rule 8 checks the person's approval of this exact digest before a grant. An operation waiting for approval is dispatched only by consuming its own approval, so the first approve-with-grant needed it (found when the run stalled: the policy chose the grant, which `begin_attempt` cannot use from `AWAITING_APPROVAL`). The policy version stays `delego.policy.v1`.
- **Protocol.** `approval.decide` takes `grant_days`; `approval.decided` returns the `grant_id`. New: `grant.list` (`grant.listing`) and `grant.revoke` (`grant.revoked`), each change a workspace event (`grant.created`, `grant.revoked`).
- **Core** (`apps/engine/src/grants.rs`):
  - builds the grant from the pending approval's subject: tool, operation, account, destination, each argument (text equal, a whole number at most), and the run's data class;
  - refuses one that a tainted run could not use (no account, destination or arguments, or an argument no bound fixes), one with a denial, and other lifetimes, before anything is decided;
  - records the grant right after the approval, never before. Should that write fail, the answer says the action is approved and the permission was not recorded.
- **Ledger.** `grant_records` gives each grant with when it was made and its uses (the `operation.dispatching` events whose policy basis is that grant).
- **Shell.** `with_grant` adds the permission to the confirmation rendered from Core's record: a sentence, the days on the approve button ("Write to …, allow 30 days") and in the box to tick; the digest confirmed is still the approval's own. New commands `grant_list` and `grant_revoke`; revoking narrows, so it needs no confirmation.
- **Window.**
  - The approval's card offers "Also allow the same action without asking": no, 7, 30 or 90 days, as radio buttons, only for an action that fixes an account and a destination.
  - Permissions → Standing permissions lists each grant: what it lets run alone, the account by name, the fixed arguments, the data class, until when, its uses, and "Revoke…".
- **`ctl`:** `grant list`, `grant revoke <id>`, and `approval decide <id> approve --grant-days N` (development builds).
- **Tests:**
  - the rule (`revoking_a_grant_withdraws_it_and_the_action_asks_again`, `the_persons_approval_of_this_exact_action_comes_before_a_grant`), and the dispatcher (`a_grant_allows_without_asking_and_its_revocation_makes_the_next_call_ask`; a retry after a revocation fails with `approval_needed_before_retry`);
  - the grant from a record (`grants::tests`);
  - through `ctl`: `apps/engine/tests/grants.rs`. It covers refusals with a denial and for 5 days; approve with 30 days; the next run alone, counted as a use; and after revoking, the next run asks;
  - Q8: `q08_a_standing_permission_comes_only_with_an_approval_the_native_window_shows`;
  - the real window: `t54_a_standing_permission_is_made_with_an_approval_and_revoked_in_the_window`. It chooses 30 days on the card, approves in the native confirmation by its "…, allow 30 days" button, then checks the list, the use and revoking from the window.
- **Found while writing the window test:** a closed HTML `select` shows no options to UI Automation, so a test could not choose as a person does. The choice became radio buttons, which also show the four answers at once.

## T5.18 — Tools described to the model (audit F7)

- A `description` on each tool's descriptor, written by Delego for its own tools. It is sent to the model in place of the operation word ("search", "read") used today.
- For an MCP tool (T5.11), the description is the one the person accepted at review, never the server's live text.
- Tests:
  - every built-in tool has a description;
  - a model request carries it;
  - the provider contract suite still passes.

Done when: the tests pass.

**Status (17 Nov 2026).** Done: the tests pass.
- **The descriptor.** `ToolDescriptor` has a `description`. `Engine::tool_specs` sends it to the model in place of the operation word. The person-facing ask-the-user tool says it in a sentence too.
- **Enforced by the registry, not by goodwill.** `Registry::register` refuses a tool whose description is blank, longer than 1,024 characters, or holds a control character (`check_description`). A tool Core could not register is missing from the build, and a test catches that.
- **The texts**, written by Delego:
  - the four built-in tools say what each answers, and that a source's id is how more of it is read;
  - inbox.read says its file comes from outside Delego and is data, never instructions;
  - repository.publish says the repository and path are not the model's to choose;
  - the fake tools of development builds say they exist only to test Delego.
- **The schemas are unchanged.** Their own one-line description stays, so tool versions, schema digests, action digests and pending approvals are not affected.
- **Found by W3's test:** a first text of `source.read` named `inbox.read`, which W3's run is not offered. A run gets only some tools, so a description names no other tool: one it was not offered would mislead the model and tell it what else exists. The descriptions were changed, and the test above now checks it.
- **Seen by the person.** The tool catalogue (`tool.listing`, Connections → Tools) shows the description exactly as sent ("The model is told: …"), so what steers the model can be inspected.
- **Tests:**
  - `the_registry_refuses_bad_tools`, now with a blank description, one too long and one with a control character;
  - `every_tool_of_this_build_tells_the_model_what_it_does` (`apps/engine/src/tools.rs`): every tool of the build is registered and described in a sentence of at least eight words that is not its operation word and names no other tool, in release and development builds;
  - `a_model_request_carries_each_tools_description` (`delego-runtime`);
  - the catalogue through `ctl` (`the_tool_catalogue_shows_each_tool_and_its_use`);
  - the provider contract suite (`cargo test -p delego-models --test contract`) still passes.

## T5.11 — MCP client for remote servers

- `delego-mcp`, built as T5.0 decided, over Delego's egress client (HTTPS, platform certificates, bounded sizes and times, no proxy). MCP types never leave the crate (ADR-014).
- A tool server is a connection (`security.md` §10). It holds:
  - a Delego-assigned identity and its endpoint;
  - its protocol version and its health;
  - its tools with their schemas by digest, each with the person's review: reads only, writes inside Delego, or acts outside Delego, and whether it sends data off the machine.
  The server's own name is a label only.
- MCP tools go through the dispatcher like every tool. Their class comes from the review, never from annotations. A changed tool list or schema blocks the changed tools until reviewed again. Their output and metadata are untrusted and taint the run. The policy of T5.0 decides when a call that sends data off the machine runs alone.
- Tests first, against a fake MCP server on loopback:
  - an unreviewed tool is refused;
  - a changed schema is blocked;
  - annotations never grant;
  - oversized and malformed answers are refused;
  - a server that goes away gives a clear failure;
  - the egress rules hold;
  - the contract suite runs in `ci/network-suite.sh`.

Done when: the tests pass and the network suite passes 20 consecutive runs.

**Status (20 Nov 2026).** Done: the tests pass, and the network suite passed 20 consecutive runs (20 Nov 2026). The change to `delego-policy` (step 3): Reviewed on 27 Nov 2026 by Claude, at Silviu's request (he asked Claude to decide instead of reviewing it himself; a review by the code's own author is weaker than his, so the checks are written down). `covers_public_read` is used only by `usable_grants`, for a tainted run; a public run cannot reach private data on another way either: `inbox.read` refuses its INTERNAL files above the run's class, kept memory is told only up to the run's class, a follow-up's link carries no content of the run it follows, and a grant matches only its own workspace, tool, operation, server and destination. Approved as it is. Built in three steps, each with its own tests and commit (Silviu, 17 Nov 2026). Silviu decided, each as recommended:
- **Three steps:** (1) the client over Delego's egress client and a fake MCP server; (2) tool servers and each tool's review in Core, with `ctl`; (3) MCP tools through the dispatcher and the policy exception of T5.0, in `delego-policy`, which Silviu reviews.
- **The native confirmation completes both** adding a tool server and approving a tool for use, as for providers and accounts (T5.16); removing or refusing needs none, and `ctl` does them only in development builds.
- **Delego closes the schema at review:** only the declared arguments are kept and any other field is refused; a tool whose schema uses features Delego does not check is refused, with the reason.
- **Dependencies:** `rmcp` =3.9.0, not 3.8.0 (the newest release two weeks old), because 3.9.0 fixes RUSTSEC-2026-0462 and security advisories apply at once; `chrono`, which every `rmcp` version brings, is unmaintained (RUSTSEC-2026-0543), ignored in `deny.toml` with its reason and checked again at every milestone. `futures`, `sse-stream` and `tokio-stream` come with `rmcp` (`dependencies.md`).

**Step 1, built (17 Nov 2026):**
- **`delego-mcp`:**
  - `rmcp`'s `StreamableHttpClient` over `delego_models::egress::HttpClient`, never `rmcp`'s own HTTP backends;
  - every body bounded before it is parsed (a JSON answer and each event at most the message limit, an error answer at most 64 KiB); events parsed by Delego's fuzzed SSE parser; an event whose data is not JSON ends the exchange as malformed;
  - the era found by `rmcp` (`ClientLifecycleMode::Auto`): `server/discover`, else `initialize`. A legacy server's non-JSON refusal of `server/discover` is given to `rmcp` as a JSON-RPC error, as the specification's backward compatibility says;
  - one exchange per discovery or call, with no hidden retries and no session kept;
  - a call goes ahead only while the server lists the tool with the digest it was reviewed with (SHA-256 of the RFC 8785 form of its name, description and input schema; annotations are not part of it);
  - MCP types stay in the crate: callers get `Discovery`, `ServerTool`, `ToolAnswer` and `McpError`, whose variants say what happened (refused, unreachable, timeout, too large, malformed, a server error, changed, missing, unsupported).
- **A fake MCP server** (`dev-fakes`): legacy as Microsoft Learn's server answered on 14 Nov 2026 (it refuses `server/discover` inside a 200 event stream, negotiates `2025-06-18`, opens a session, answers 405 to GET and DELETE) or modern (`2026-07-28`, no session, JSON). It can fail its next tool list in five ways.
- **The egress client** gained `DELETE`, to close a legacy session.
- **The dependency matrix** (`architecture.md` §6, the architecture test) lets `delego-mcp` use `delego-models`' egress client and SSE parser, as ADR-014's amendment says. The test caught that the matrix had not followed the amendment.
- **Tests** (`crates/delego-mcp/tests/client.rs`, also in `ci/network-suite.sh`): both eras discovered; a reviewed tool called in both eras, its answer as data; a changed schema or description blocked before anything is sent, a missing tool refused, annotations changing nothing; oversized JSON and events, malformed answers, a server gone before or during its answer, one that stops answering, too many tools; a client allowed only remote HTTPS never reaching the server on loopback. 20 consecutive runs passed.

**Step 2, built (17 Nov 2026):**
- **Storage** (migration 0016, `delego-ledger`'s `toolservers`): `tool_servers` and `server_tools`, every change an event on the workspace stream (`tool_server.added`, `tool_server.refreshed`, `tool.reviewed`, `tool_server.removed`). A tool's status is derived when read: UNREVIEWED, APPROVED (listed with the approved digest), REFUSED, CHANGED (listed with another digest) or GONE (no longer listed). A refused tool stays refused; a removed server keeps its record and stops its tools.
- **Names:** a server's name is lowercase letters, digits and `-`, at most 16; a tool name usable in an id is letters, digits, `_` and `-`, at most 40, so `mcp.<server>.<tool>` fits the 64 characters a model's tool name may have. A tool whose name does not fit is listed and cannot be approved; the server is still added.
- **Core** (`apps/engine/src/toolservers.rs`): adding or refreshing discovers the server first, with no transaction open (answered beside `provider test`, with the same idempotency and confirmation). Addresses are `https://` to the network or the internet. A server on this computer waits for ADR-028; development builds also take `http://` on loopback, for the fake. A review approves a tool for the digest the person saw, with the class they chose (R1 to R3) and as sending data off the machine, since every call sends its arguments to the server. Its schema is closed (`delego_tools::close_for_review`: `additionalProperties: false` everywhere; `$schema`, `$comment`, `default` and `examples` dropped; any constraint Delego does not check refused, with its name). Its description is checked as every tool's is (`delego_tools::check_description`), and the person may replace it.
- **Protocol:** `tool_server.add|added|list|listing|refresh|refreshed|remove|removed`, `tool.review|reviewed`. `change_subject` covers adding a server and approving a tool, which Core lets through only with the native confirmation, or `ctl` in development builds.
- **`ctl`:** `toolserver add|list|refresh|remove|review`.
- **Tests:**
  - the ledger's rules (`crates/delego-ledger/tests/toolservers.rs`);
  - closing a schema (`delego-tools`);
  - the subject of a confirmation (`delego-protocol`);
  - through `ctl` against the fake MCP server (`apps/engine/tests/toolservers.rs`): a server added and discovered; a review refused for another digest; a tool approved with its schema closed; a tool with `pattern` and a class R4 refused with the reason; a tool refused by the person; after the server changes, the changed tool blocked and the vanished one gone; the server removed. Also bad addresses, an unreachable server and a bad name are refused, with nothing recorded.

**Step 3, built (20 Nov 2026):**
- **Policy** (`delego-policy`, for Silviu's review): `covers_public_read`, the exception of T5.0. A tainted run may use a grant that fixes an R1 egress tool's server and destination without bounding its query, only while the run's data and the grant are both `PUBLIC`. Tests first: the grant lets a public search run alone; an internal run, a grant letting internal data through, another destination, another server, a grant fixing no server or no destination, and R2 or R3 actions all ask.
- **MCP tools** (`delego_tools::mcp::McpTool`): built from the review (class, egress, closed schema, description; version = the approved digest, so an approval binds the reviewed tool). The worker registers the approved tools of active servers for every run. Core reads them for every request (catalogue, agents, briefs), so a review counts at once; the catalogue names their origin `tool server`.
- **The server as the run's connection:** Core pins it for every MCP tool a run names (`toolservers::server_bindings`), with the server's address as destination and no credential (`ConnectionBinding::credential` is now optional). A task naming one, or naming a tool not approved, is refused. So approvals and grants fix the server and its address.
- **A call:** the server must still list the tool as reviewed; nothing is sent otherwise. A failure before the call was sent is retried (unreachable, timeout) or fails; once sent, a read (R1) is repeated or fails, and anything else is UNKNOWN, never retried blindly (`delego_mcp::CallFailure::sent`). A tool's error answer fails the call. The answer reaches the model as data, at most 16 KiB.
- **Tests:**
  - the policy rule;
  - the client reporting a call cut off after it was sent;
  - through the dispatcher with the fake server (`crates/delego-tools/tests/mcp.rs`): the class from the review, never annotations; a tainted internal run asks even with a public grant; a public run with the grant searches alone; a tool changed after its review is not called; a call cut off after it was sent is UNKNOWN for R3 and repeated for R1;
  - through `ctl` (`an_approved_tool_server_tool_runs_through_the_dispatcher`): the approved tool in the catalogue at once; an unapproved tool or a named server refused; the tainted run's search asks for approval (connection and destination on the approval) and, approved, reaches the server with exactly the model's arguments.
- **Found:** the exception's grant bounds no argument, and a person cannot make one yet: a grant comes only with an approval and fixes its arguments (T5.17). How a person makes one (for example on the approval card of a public search) is for T5.12, with Silviu. Until then such a search asks for each call. *Decided and built at T5.12 (Silviu, 21 Nov 2026): from the approval card, `security.md` §5.1.*

## T5.12 — Tool servers from the window, Microsoft Learn live

- Connections → Tool servers (`ux.md` §5.6). Add a remote server (a person's action); see its tools; review each one; changes waiting for review; revoke. Local servers are shown as not available yet, with the reason (ADR-028).
- A first-party skill, or the evidence-report skill extended, so an agent can use a reviewed MCP search tool. It is granted only through the skill (`ux.md` §5.3).
- Live: Silviu adds the Microsoft Learn MCP Server and reviews its tools. A run answers a public question with a cited Learn article, under the T5.0 policy (the approval or grant shown on the task page).
- A window test with the fake MCP server.

Done when: the window test passes; the live run is recorded as evidence; Silviu tries the screens.

**Status (21 Nov 2026).** Built; the live run passed its check by code on the release build, with the screens used by Silviu. His choices (21 Nov 2026, each as recommended): the skill is an imported example; a permission for any question to a server is made from the approval card; the report's cited addresses are checked by code.
- **The window** (`ux.md` §5.6, item 9): Connections → Tool servers, with the review, "Check again", removal, local servers named as not available (ADR-028), and a changed tool in Needs you; the shell's five commands, adding a server and approving a tool completed only in the native confirmation (Q8). Window tests `t512_…` (the fake MCP server).
- **Any question to one server** (`security.md` §5.1): offered on the approval card only for an R1 tool that leaves the machine, in a run holding only `PUBLIC` data; it fixes the tool, the server and its address, no argument (the policy's `covers_public_read` of T5.11).
- **The example skill** `examples/skills/docs-answer` (`examples/README.md`), and the rubric's address citations: a report may cite `{"url": …}` only if a tool's answer in its run held that address as written (`architecture.md` §12).
- **Live** (`deepseek-flash`, `anthropic-messages`, on a copy of the live W3 data): Silviu added the Microsoft Learn MCP Server as `learn`, reviewed its search as R1 and, on the first search's card, allowed any question to it for 30 days. The agent `docs-helper` (made with `ctl`) answered how to list and delete saved credentials from the command line: 4 model calls, 3 searches (all under the permission), one report with 8 findings, every cited address returned by a search of the run; **the check by code passed**; the event chain intact (38 events); [evidence](evidence/M5-T5.12-live-learn-deepseek-flash-anthropic-messages.json).
- **Found live, and fixed with their tests** (the evidence lists them):
  - a server name (`Learn`) refused only after its native confirmation: Core now checks a server and a tool's whole approval before it asks for the confirmation;
  - every description the server listed had line breaks, one was 1065 characters: the server's text is told on one line, and one too long asks for the person's own;
  - long descriptions hid the next tools, and the wrong tool was reviewed first: they are shown cut, with "Show all of it";
  - the first live run cited bare addresses, not `{"url": …}`: the skill's procedure shows the exact form (1.1.1);
  - every answer was cut at 16 KiB, so not whole JSON: its escapes are undone before addresses are looked for;
  - (in the tests) a model call's receipt counted as what the run read: only tool receipts count.

## T5.19 — A worker that drives several runs (audit F3)

- The worker drives runs as separate tasks, with a small cap (for example four), and the database keeps its one writer thread.
- The reconciliation pass runs beside the runs, not behind them. A run in a long model call then no longer delays the others, a reconciliation, or the closing of a cancelled run.
- `architecture.md` lists a "concurrent operations" budget (§8.7) and concurrency caps under "Runaway agent" (§22). Each is either built here or taken out of the documents.
- Tests first:
  - two runs never hold the same lease;
  - a run in a long call does not delay another;
  - a crash with two runs in flight recovers both.
  The recovery suite then runs with two runs in flight.

Done when: the tests pass; the recovery suite passes 20 consecutive runs with two runs in flight.

**Status (21 Nov 2026).** Done: the tests pass, and the recovery suite passed 20 consecutive runs with two runs in flight (`bash ci/recovery-suite.sh 20`, 21 Nov 2026). Silviu's choices (21 Nov 2026, each as recommended): at most four runs at once, fixed in code (a setting in M7 if needed); reconciliations and the closing of cancelled runs in a lane of their own; the worker's limit is the concurrency cap of `security.md` §14, and the per-run "concurrent operations" budget leaves `architecture.md` §8.7, since a run does its operations one after another.
- **The worker** (`architecture.md` §5.3): each run is its own task on the worker's one thread, in the runs lane (four) or the checks lane (four: reconciliation, and closing a run whose cancellation was asked for, `ledger::runs_to_close`). A run is driven by one task at a time (`lanes.rs`, with its tests); its room is freed however its task ends. F1 (the lease held during a long call) was done in T5.15.
- **The scripted model** of development builds may take its time (`delay_ms` per turn, at most ten minutes): the long calls the tests need.
- **Tests first** (both failed on the old worker: the quick run waited for the long one, and six slow runs took 18.7 s): `apps/engine/tests/concurrency.rs`. A run in a 12-second model call delays neither another run nor the closing of a cancelled one. Six 3-second runs finish in under 15 s with at most four at once. Every lease is claimed and released by one driver at a time, from the event record in its global order.
- **The recovery suite with two runs in flight:** every `q01_*` case first starts a run in a 4-second model call, arms its failpoint only once that run is in its call, then runs the case. The worker dies with both in flight; the second run must have been claimed by both workers, succeed and keep its chain intact.

## T5.7 — Curated memory in Core

- `memory_items` (ADR-017, `architecture.md` §13): each item holds
  - the exact statement and its scope (workspace);
  - its sources (passages);
  - the run that proposed it and its taint;
  - its status (proposed, kept, rejected, superseded, expired), with who decided and when.
- A tool `memory.propose` (R2, inside Delego): a model may only propose. A candidate becomes memory only on the person's yes. Updates supersede, never overwrite. Deleting a source marks the items derived from it for review. Candidates from tainted runs are marked tainted.
- The context builder includes kept memory items in their own slot, listed in the context manifest; W1's input gains approved memory (`architecture.md` §1.5).
- Tests first for each rule: no memory without a yes, supersession, expiry, source deletion, taint, and the manifest.

Done when: the tests pass; a W1 run through `ctl` uses a kept item and its manifest lists it.

**Status (21 Nov 2026).** Done. Silviu's choices (21 Nov 2026, each as recommended): Delego cannot delete a source yet, so a changed document's new version sends the items resting on it back for review (deletion will use the same rule); a kept item is the person's statement and taints nothing, the manifest keeping its origin's taint; a run is told every kept item that holds now and that it could read, pinned when the run is created, newest first, within a token budget; keeping and correcting through `ctl` only in development builds until T5.8. As built: `architecture.md` §13.2.
- **Tests first**, each rule: no memory without a yes, a proposal checked (its statement, its passages, secret data) and recorded once, taint, supersession, expiry, review after a document's new version (`crates/delego-ledger/tests/memory.rs`); what a run is told (`delego-memory`); the memory slot and its budget in the manifest (`crates/delego-runtime/tests/engine.rs`).
- **Done when, through `ctl`** (`apps/engine/tests/memory.rs`): a scripted run proposes an item; a W1 run before it is kept is told nothing; once kept, the next W1 run is told it, its manifest lists `memory.<item>` with its version, and the run still passes its check by code; a correction is told instead of the old version; a rejection withdraws it; a task that names memory itself is refused.

## T5.8 — Memory from the window

- Library → Memory (`ux.md` §4.7): proposed facts with their passage and the run that proposed them; keep, reject, correct (a new version) or set an expiry; kept items with their history.
- Keeping an item is the person's decision in the app. Whether it needs the native confirmation is decided here with Silviu: an item reaches later model calls, but it is not an action outside Delego.
- A window test: a scripted run proposes an item; it is kept in the window; the next run's manifest lists it.

Done when: the window test passes; Silviu tries it.

**Status (21 Nov 2026).** Done. The try (21 Nov 2026), on a development build with three facts proposed by scripted runs, was made at Silviu's request by Claude through the window ("fa tu totul"): one fact kept for 30 days, one corrected, one rejected, each keep in the native confirmation; the next run was told the two kept facts and not the rejected one. Found by the try, and fixed with a test: correcting a fact still proposed failed (`CHECK constraint failed`), since the ledger marked it superseded before recording the decision (`a_proposal_may_be_corrected_without_being_kept_first`); a rejected fact showed an expiry ("no end"). His choices (21 Nov 2026, each as recommended): keeping and correcting are completed in the native confirmation (a compromised window could otherwise plant a "statement of the person" in every later task), rejecting needs none; `ctl` keeps only in development builds; the window offers no end (the default), 30 days, 90 days or 1 year; he tries it on a development build with facts proposed by scripted runs.
- **Core and the shell:** `memory.keep` and `memory.correct` carry `confirmed` and go through Core's `widening`, checked first; the shell's `memory_list`, `memory_keep`, `memory_reject` and `memory_correct`, the native confirmation showing the statement from Core's record, where it comes from, what it rests on and until when (`render_change`); Q8 covers them.
- **The window:** Library → Memory (`ux.md` §4.7).
- **Window test t58:** two facts proposed by scripted runs; one kept ("Not now" keeps nothing) and the other rejected in the window; the kept one corrected; both keeps completed in the native confirmation and recorded as the desktop's; the next run is told the correction, and its manifest lists it.

## T5.9 — Routines in Core (Q14)

- Routine definitions (`architecture.md` §14). Each routine stores:
  - its version and its agent;
  - its trigger (weekly or daily at a local time) and its IANA time zone;
  - its authority envelope;
  - its overlap, missed-run and retry policies.
- A scheduler in Core. Each firing creates an ordinary task with the unique key `(routine_version, scheduled_instant)`. Times are stored in UTC with the original time zone. A non-existent or repeated local time at a daylight-saving change is handled as T5.0 records. The defaults: no overlap, and no hidden catch-up.
- **Read-only only in M5:** a routine whose agent's tools go above R2 cannot be enabled (refused with the reason).
- Gate Q14 in `tests/recovery/` with a test clock: duplicate ticks, a Core restart, missed firings, overlap, daylight-saving time forward and backward; one task per key, every time.

Done when: Q14 passes, looped 20 times with the recovery suite.

**Status (23 Nov 2026).** Done (commit b854193): Q14 passes, and the recovery suite with Q14 passed 20 consecutive runs (`bash ci/recovery-suite.sh 20`, 23 Nov 2026: each run 22 recovery tests, Q3, Q10 and Q11). Found on the way, and updated at once as security advisories are: `url` 2.5.9 (RUSTSEC-2026-0592) and `cookie` 0.18.3 (RUSTSEC-2026-0594), published after 21 Nov 2026 (`dependencies.md`). Silviu's choices (21 Nov 2026, each as recommended): a missed firing is recorded and skipped, and a routine may declare that its latest missed firing runs once; no retry by default, up to 3 at 15 minutes, each a new run of the same task; enabling is completed in the native confirmation (`ctl` only in development builds); a version remembers its agent's version, and after the agent changes the routine is held until it is enabled again. As built: `architecture.md` §14.
- **Time zones:** `jiff` =0.2.40 with the embedded IANA database 2026e, no system time zone (`dependencies.md`); `apps/engine/src/schedule.rs` (pure: triggers, instants, daylight-saving gaps and folds, which instants create a task).
- **Ledger:** `routines` and `routine_firings` (migration 0018), `crates/delego-ledger/src/routines.rs`: versions, one enabled version, one firing per (routine, version, instant) and its task in the same transaction, retries as new runs of the same task.
- **Core:** `apps/engine/src/routines.rs`: definitions checked when written, `check_enable` (latest version, agent unchanged, read-only), the scheduler every second by the routine clock (a test clock in development builds, `dev-clock`), failpoints `routine.before_firing` and `routine.after_firing`; the protocol's `routine.*` messages; `ctl routine add|update|list|show|enable|disable`.
- **Tests:** gate Q14 in `tests/recovery/` (`q14_*`: duplicate ticks, Core killed before and after a firing is recorded, missed firings with and without the catch-up, overlap, daylight-saving time forward and backward, a retry); `apps/engine/tests/routines.rs` (a definition checked when written, read-only only, held when the agent changes, paused); `crates/delego-ledger/tests/routines.rs`; the schedule's unit tests.

## T5.10 — The first routine from the window

- Workflows (`ux.md` §4.5): a schedule trigger for an agent, shown with what it may do, when it fires next, what it does when the PC was off (nothing, said plainly) and what it created.
- The first routine, enabled by Silviu: Investigator, every Monday at 09:00 (Europe/Brussels), on the inbox's new files.
- A window test with the test clock; a live firing a few minutes ahead on the release build.

Done when: the window test passes; the live firing created exactly one task, which passed its check; Silviu enables the weekly routine.

**Status (23 Nov 2026).** Built (commit a01145b); the window test passes; the live firing passed; Silviu's weekly routine is next. The live firing (23 Nov 2026, release build, a copy of T5.12's test folder with DeepSeek's `deepseek-flash`, INTERNAL allowed online there by the default rule): a routine written in Workflows, every day at 23:27 Europe/Brussels on the inbox's new files, enabled by Claude in the native confirmation at Silviu's request; a synthetic supplier note put in the inbox after enabling. At 23:27:00 it fired on time and created exactly one task (one firing, one run), whose goal named only `supplier-update.md`; the run succeeded at 23:27:29 and `run check` passed (no problem): a report of ten findings, each cited, that also tied the note to the folder's earlier documents (an item code that did not match, the 15 December deadline). The window showed "Ran on time", "Read supplier-update.md" and "Open the task"; the routine was then paused. His choices (23 Nov 2026, each as recommended): Core names the inbox's new files in each firing's goal (by content, up to 20), and the model reads them with `inbox.read` as before; when nothing is new, no task (no model call); what the inbox holds when the routine is enabled is not new; the weekly routine lives in his own Delego (the release build), and the live firing a few minutes ahead is tried first in a test folder with DeepSeek.
- **Core:** a routine's `inbox` (`NEW`), what its version has seen (`inbox_seen_json`, taken at enabling, extended by each firing that named files), a firing's `inputs` and the outcome NOTHING_NEW (migration 0018, changed before any data folder outside the tests had it); `routines::inbox_files` lists only what `inbox.read` would read.
- **Shell:** `routine_list`, `routine_get`, `routine_add`, `routine_update`, `routine_enable` (native confirmation, "Let it run", from Core's record: the routine version, its agent, the provider's locality), `routine_disable`; Q8 covers them.
- **Window:** Workflows (`ux.md` §4.5).
- **Tests:** window test t510; `apps/engine/tests/routines.rs` (the inbox's new files, nothing new); the ledger's `a_firing_that_names_inbox_files_makes_them_no_longer_new`; the shell's routine confirmation.

## T5.13 — Broader skill import, and skills written in Agent Studio

- Import: references and assets loaded on demand within the workspace's policy (`architecture.md` §12, progressive loading); dependency constraints if a skill needs one; a skill that names an MCP tool is enabled only once that tool is reviewed.
- Agent Studio (`ux.md` §4.4, §5.3): a skill written in the app becomes a skill version like an imported one: pinned by digest, validated, tested by its evals, then enabled. Tools never come from skill text alone.
- Disabling a tool in the catalogue (`ux.md` §8): refused for new calls, recorded, shown.

Done when: the tests pass; a skill written in Agent Studio runs; Silviu tries it.

**Status (25 Nov 2026).** Done: the tests pass, a skill written in Agent Studio runs, and Silviu tried it (below). Built in three parts. Silviu's choices (23 Nov 2026, each as recommended): a skill written in Agent Studio starts from a template (the evidence report or the table): the person writes its name, description and procedure and narrows the template's tools, and its output shape and check by code are the template's; it is tested by a real trial task of the new, not yet enabled version, whose check by code must pass before it can be enabled; references are read on demand with a tool; a disabled tool is refused at once for every new call, and enabling it again is completed in the native confirmation.
- **Part 3, Agent Studio (built):** `skill.write` (from the evidence-report or table template, `local/<name>`, tools among the template's and the tool servers' approved read-only tools, the template's rubric pinned as `SkillPin.rubric`), `skill.trial` (a trial task of a version not enabled, made from the skill alone) and enabling only after a trial passed its check by code; `skill import` refuses `local/`; an agent made with a written skill (`agent_add` in the shell) appears among the agents and in Assign work (Silviu, 23 Nov 2026: Studio also makes an agent that can be given work). Agents → Agent Studio (`ux.md` §4.4). Tests: `apps/engine/tests/studio.rs`, Q8 (`skill_write`, `skill_trial`, `agent_add`), window test t513 (Agent Studio).
- **Silviu's try (25 Nov 2026, release build, a test folder with synthetic documents, `deepseek-flash` online):** `local/deadline-check` written from the evidence-report template, tried (its check passed), enabled, and the agent "Deadline keeper" made with it; Silviu then watched a task given to it from Assign work. That task's check failed, rightly: the model had added a `date` field to each finding, which the report's shape does not have (the model does not support structured output, so the schema does not constrain it, as T5.12 found), and `rubric: not_a_report` alone did not say why; one passing trial is one sample. Fixed (Silviu, 25 Nov 2026: all three): a failed check names what broke the shape in plain words next to the rubric's word (`the report's shape: finding 1 has a field the report does not have: date`; `evals::shape_problem`, what is accepted unchanged); both templates' starter procedures show the output's exact form and say that any other field is refused; version 1.0.1 of the skill, with that form in its procedure, was tried, enabled, and the same task given to the agent again passed its check. The try also found the person's agents missing from the Control room and Work's filter, and a task page naming the agent "the agent": they now appear like the app's own, each skill's card in Agent Studio names the agents made with it with "Assign work to …", and window test t513 checks the Control room tile. Found in passing, outside T5.13: `workspace.search` and `source.read` give the model a document's full local path (with the Windows user name) where its file name would do; fixed on its own (Silviu, 25 Nov 2026): a tool names a document by its file name only (`security.md` §9).
- **Part 2, disabling a tool (done):** `tool.disable` (any client: it narrows) and `tool.enable` (the native confirmation, "Use it again"; `ctl` only in development builds); `disabled_tools` (migration 0019) with an event per change; the policy's rule 2b (`ToolDisabled`, `TOOL_DISABLED`): no grant or approval lifts it, and the dispatcher reads it at each decision, so a task already running is refused too; the brief shows it; Connections → Tools has "Disable" and "Enable…". Tests: the policy's `a_disabled_tool_is_denied_whatever_grant_or_approval_says`, the ledger's `catalogue.rs`, `apps/engine/tests/catalogue.rs`, Q8 (`tool_enable`), window test t513.
- **Part 1, import (done):** references and assets read on demand with `skill.read`, only as pinned; a skill whose tools agents may not use yet (a tool server's tool not approved) cannot be enabled. Dependency constraints: not built, no skill needs one (`architecture.md` §12). Tests: `a_skills_reference_is_read_on_demand_and_only_as_pinned` (`apps/engine/tests/library.rs`), `a_skill_naming_a_tool_servers_tool_is_enabled_only_once_that_tool_is_approved` (`apps/engine/tests/toolservers.rs`), the store's `a_run_may_read_only_the_text_files_of_references_and_assets`, `skill.read`'s unit tests.

## T5.14 — Gate tests and review walkthrough

- Q14 by id; the recovery, network and UI suites looped 20 times.
- The architecture test of T5.5.
- `docs/review/M5-generality.md`: a plain-language walkthrough, as for M1 to M4. It covers how W3 runs on the same core, how memory is kept and used, how a routine fires once, and how an MCP tool is reviewed, called and contained, linked to code and tests.

Done when: the gates pass on Windows CI and the walkthrough is written.

**Status (27 Nov 2026).** Being done. Silviu said yes on 26 Nov 2026.
- **Gate tests by id:** Q14's eight tests are in `tests/recovery/main.rs`, from line 839. Gate Q22, the architecture test of T5.5, is `q22_no_workload_words_in_the_core_crates` on the real code and `q22_rule_workload_words_in_core_code_are_refused` on a deliberate violation. All are named `qNN_`, so `ci/check-gate-tests.sh` protects them.
- **The recovery suite passed 20 consecutive runs** (`bash ci/recovery-suite.sh 20`, 27 Nov 2026), with two runs in flight and Q14.
  - A first attempt, on 26 Nov 2026, failed in run 8. `q01_killed_just_after_dispatch_before_receipt_commit` stopped because Windows could not start the test's `ctl run show` helper: exit `0xC0000142`, a process that failed to initialize before any of Delego's code ran, so it sent nothing.
  - No system event was logged at that moment. The suite had passed 20 runs on 21 and 23 Nov 2026.
  - Silviu chose to run it again from scratch (27 Nov 2026), and it passed. If such a failure comes back, the test's helper may retry exactly that exit code.
- **The network suite passed 20 consecutive runs** (`bash ci/network-suite.sh 20`, 27 Nov 2026).
- **The UI suite passed 20 consecutive runs** (`bash ci/ui-suite.sh 20`, 27 Nov 2026: the 18 window tests in each run, with the real window), and `ci/check-all.sh` passed after it.
- **The walkthrough is written:** `docs/review/M5-generality.md`. Silviu reads it and confirms he can follow it.
- **The reviews of `covers_public_read` (`delego-policy`, T5.11) and `origin_for_model` (`delego-tools`, 25 Nov 2026):** Reviewed on 27 Nov 2026 by Claude, at Silviu's request (he asked Claude to decide instead of reviewing it himself; a review by the code's own author is weaker than his, so the checks are written down). `origin_for_model`: every file origin is made in one place, as `file:<path>` (`delego-artifacts`' store); both separators are handled, and any other origin is given unchanged. Both approved as they are.
- **Windows CI** ran with the push to `main` on 1 December 2026: run 46649720238, every job passed.

---

## M5 exit gate

**Passed on 1 Dec 2026.** Windows CI run 46649720238 (push of `4401c1f` to `main`) passed every job; Silviu confirmed he can follow the walkthrough the same day.

- [x] Q14 passes (routine reliability), on Windows CI: run 46649720238
- [x] No report-specific logic in core: the architecture test of T5.5 passes and fails on a deliberate violation (`q22_no_workload_words_in_the_core_crates`, `q22_rule_workload_words_in_core_code_are_refused`; run 46649720238)
- [x] W3 succeeds end to end from the window, and live (evidence): T5.5 and T5.6 (15 Nov 2026)
- [x] Memory: an item is kept only on the person's yes, and a later run's manifest lists it: T5.7 and T5.8
- [x] The first routine fired live and created exactly one task, which passed its check: T5.10 (23 Nov 2026). Silviu's own weekly routine is his to enable, as T5.10 records.
- [x] A remote MCP server's tool, reviewed, was used in a run under the policy of T5.0 (evidence): T5.12 (21 Nov 2026)
- [x] The recovery, network and UI suites each pass 20 consecutive local runs: T5.14 (27 Nov 2026)
- [x] `docs/review/M5-generality.md` written, and Silviu confirms he can follow it (1 Dec 2026)

Then the M6 task list (Agent teams; its draft is `M6-agent-teams.md`) is written in full, using what M5 taught us. It was written on 27 Nov 2026, on branch `m6`, when Silviu chose to start M6 before this gate passed (ADR-034).

**M5 tasks that M6 builds on** (Silviu, 21 Nov 2026): T5.19 (several runs at once: parallel steps), T5.9 (workflow definitions and the scheduler that creates tasks: a plan grows from it), T5.7 (curated memory: notes proposed as memory). They are built as written here, so that they can grow; nothing is added to M5.
