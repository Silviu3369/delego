# M6 — Agent teams

Status: **gate passed on 7 Dec 2026** (Windows CI run 47703582321 and Silviu's confirmation of the walkthrough); M7 is next. Silviu started M6 on its own branch `m6` on 27 Nov 2026, before M5's gate passed. On 1 Dec 2026, once that gate passed (Windows CI run 46649720238 and his confirmation of M5's walkthrough), `main` was moved forward to `m6`, and M6 goes on on `main`.

The task list was drafted on 21 Nov 2026 and written in full on 27 Nov 2026 (T6.0). Daily-use hardening, numbered M6 until 21 Nov 2026, is now M7 with the same content (`architecture.md` §21).

## Goal

Agents work together on one piece of work. Each knows what the others did, and they do not overlap. They share a memory, and a coordinator checks the work and gives directions. Authority stays exactly where it is today.

The design is `ideas.md` I-14, which joins I-12 (plans Core runs) and I-13 (the shared state of the work). Its sources are in `sources.md`, with its check against the vendors' own guidance (21 Nov 2026). The decisions are ADR-034.

In short:
- **Core is the conductor.** The person approves a plan. Core starts each step, enforces it and records it. No model decides at run time what runs.
- **A coordinator agent is the team lead.** It checks each step's work and gives directions only as moves from a closed list that Core validates. It never approves an action, adds a tool or changes the plan by itself.
- **No overlap, by code.** Each step owns the outputs it declares, and Core assigns each step once. Steps that act outside Delego never run at the same time.
- **Communication without a channel for instructions:** outputs pass as exact versions, typed notes are shown only as data, questions go to the person, and plan changes are approved by the person.
- **Shared memory in four tiers:** the work board (Core writes it), the outputs, the notes, and curated memory (kept only on the person's yes). Each tier is filtered by data class.

## Built on M5

- T5.19: a worker that drives several runs, for parallel steps.
- T5.9: routine definitions and the scheduler that creates ordinary tasks; a plan grows from it.
- T5.7: curated memory.
- T5.3: agents.
- T5.17: grants.
- M4's hand-over of exact artifact versions.

## Words

The core crates stay free of workload words (gate Q22: no "report", "finding", "evidence", "table", "publication", …). What the draft called a coordinator's "findings" is an **issue** in code. A note is an **observation**, a **question** or a **blocker**. Reports and tables stay in skills, their checks and the app.

## How to work in M6

As in M5:
- **Tests first** for every invariant.
- **One task at a time**, each commit naming its task.
- **`bash ci/check-all.sh`** before every commit.
- **Silviu reviews** each change to `delego-policy`, the `delego-tools` dispatcher, `delego-ledger` and `delego-win`. M6 should need none in `delego-policy`, since ADR-034 changes no authority. If one is needed, stop and ask.
- **Live runs:** only on DeepSeek's credit, with synthetic documents.

---

## T6.0 — Decisions and an ADR

- The plan as a runtime primitive.
- The coordinator's closed list of moves.
- Whether approving a plan needs the native confirmation.
- The most steps that may run at once.
- Whether notes outlive their plan.
- F8 (fast tests for the frontend, from the external audit), since this milestone adds the Workflows screen.
- W4, the gate's workload.

Done when: the ADR is accepted and this task list is written in full.

**Status (27 Nov 2026).** Done. ADR-034 is accepted. Silviu decided (27 Nov 2026, each as recommended):
- **Approving a plan** is completed in the desktop's native confirmation, as enabling a routine is. It approves no action.
- **At most 3 steps at once**, and only steps whose tools stay up to R2. A step that may act outside Delego never runs beside another step of its plan.
- **Notes** stay in the plan run's record, read-only. They are never shown to another plan and reach later work only as a memory item the person keeps (T6.8). Deleting them follows M7's retention.
- **The coordinator's moves** are the seven of I-14, fixed in ADR-034. Each is built when what it acts on exists: the first five and the choice of the next ready step in T6.4, and adding a fan-out item in T6.6.
- **F8 is in M6:** Vitest with Testing Library and jsdom, development dependencies only (T6.10). There is no lint.
- **W4 stays as drafted.** Several Investigators each read one document; the coordinator checks their work; a merge step writes one report, which is published through W2 to the disposable repository. W4 runs scripted first, then once live with two or three short synthetic documents, on DeepSeek's credit. The publication asks for the person's approval in the native confirmation, as in M4.

Gates Q23 (plan recovery) and Q24 (team containment) are added to `quality-gates.md`, so `ci/check-gate-tests.sh` protects their tests from the start.

## T6.1 — Plans in Core (phase A: one step after another)

- **A migration** for plans, plan versions, plan runs and their steps.
  - A plan version holds its steps. Each step has a key, an agent at a version, a brief (goal, the person's choices, acceptance, as a task's), its inputs (an earlier step's key and an owned output's path), the steps it waits for, and its owned outputs.
  - A version also holds the plan's limits: model calls, total tokens, rework rounds and a deadline.
  - A plan run holds its status, why it waits, and what its limits have spent. Each step of the run holds its status and its task.
- **`delego-ledger` `plans`:** write a version (a draft), approve it, start a run, start a step, close a step, stop. Each is one transaction, with its event on the plan's stream.
- **Checked when written** (refused with the reason):
  - an unknown agent, or an agent at another version than the one named;
  - an input naming a step that does not come before it, or an output it does not own;
  - a cycle;
  - an input above the step's data class;
  - two steps that may run at once owning one output;
  - a limit missing or above Core's maximum.
- **The executor** (`apps/engine`, beside the routine scheduler):
  - Each tick, for each plan run, it starts the steps whose waits succeeded and whose inputs passed their checks. Each step's task is created with its first run in the transaction that records its start, resolved as `task.submit` would resolve it, with the inputs handed over as exact versions (M4).
  - In this task, steps run one at a time.
  - A failed step, or a check that does not pass, stops the plan with the step and the reason, and asks the person: stop, or run the step again (a new run of the same task).
  - When a limit is spent, no step starts, and the run says which limit.
  - Each step's run budget is the smaller of its agent's envelope and what the plan has left.
- **`ctl`:** `plan add <file>`, `plan update <id> <file>`, `plan list`, `plan show <id>`, `plan stop <run>`.
  - `plan run <id> <version>` needs `--features dev-approvals`. Release builds approve in the desktop's native confirmation (T6.5).
- **Tests first:**
  - the ledger's rules (each refusal above, one transaction per move);
  - `apps/engine/tests/plans.rs` through `ctl`, with two steps on the scripted model: the second step's run is given the first's output as its exact version (path, version, SHA-256), pinned as M4's hand-over is (reading it through a tool comes in T6.2);
  - gate Q23 in `tests/recovery/` (`q23_*`): Core aborted just before and just after it records a step's start (which creates the step's task) creates it once; Core and its worker killed while a step's run is in its model call resume the plan in order, the same run recovering as any run does.

Done when: the tests pass and the recovery suite passes 20 consecutive runs with a plan in flight.

**Status (27 Nov 2026).** Done: the tests pass, and the recovery suite passed 20 consecutive runs with Q23's plans in flight (`bash ci/recovery-suite.sh 20`, 27 Nov 2026). It was built in three parts: the ledger, then the executor with the protocol and `ctl`, then Q23. The ledger part waits for Silviu's review.

**Part 1 is built: the ledger.** The tests were written first, and they failed until the code existed.
- **Migration 0020:** tables `plans`, `plan_runs` and `plan_run_steps`.
- **Ids:** `PlanId` and `PlanRunId`.
- **A stream for each plan run:** `StreamId::Plan`, a new kind of event stream in `delego-ledger`'s events. It is hashed and verified like the others.
- **`delego-ledger` `plans`:** `check_plan`, plus `add_plan`, `update_plan`, `start_plan_run`, `start_step`, `close_step`, `retry_step`, `hold_plan_run`, `stop_plan_run` and the readers. Each one is a single transaction with its event.
- **What the ledger enforces itself:**
  - each step's task is created once, only after the steps it waits for have succeeded;
  - at most 3 steps run at once;
  - a step that may act outside Delego runs alone;
  - a step succeeds only with one exact version of each output it owns;
  - a held, stopped or ended plan run starts no step.
- **Tests:** `crates/delego-ledger/tests/plans.rs`. The storage test's list of tables names the three new ones.
- **Review:** this part changes `delego-ledger`, so it waits for Silviu's review.

**Part 2 is built: Core, the protocol and `ctl`.** The tests were written first, and they failed until the code existed.
- **The protocol:** `plan.add`, `plan.update`, `plan.list`, `plan.get`, `plan.start` (a change the native confirmation completes), `plan.stop` and `plan.retry`, each with its answer. The schemas are regenerated.
- **Core** (`apps/engine/src/plans.rs`) checks a definition whole when it is written and checks a run whole before it starts. Its executor looks every second (`architecture.md` §14.1).
- **The run configuration** gains `plan` (`PlanPin`). A task that names it is refused.
- **The plan's limits:** each step's run is given at most what the plan has not given its other steps' runs (reserved budgets). Changed on 6 Dec 2026, after W4 live (T6.9): a run that ended counts what it used.
- **`events verify`** checks a plan run's own chain.
- **`ctl plan`:** `add`, `update`, `list`, `show`, `run` (development builds), `stop`, `retry`.
- **Tests:** `apps/engine/tests/plans.rs`, through `ctl` with two steps on the scripted model:
  - what is refused when written;
  - the steps run once and in order;
  - the later step is given the earlier one's output as its exact version;
  - the limits are shared;
  - a spent limit makes the plan wait;
  - a step that did not write what it owns fails, is tried again as a new run of its task, and the plan is stopped.

  The protocol's `change_subject` test covers `plan.start`.

**Part 3 is built: gate Q23** (`tests/recovery/`, `q23_*`, three tests).
- **Core aborted just before it records a step's start** (`plan.before_step`): after Core starts again, the step's task is created once.
- **Core aborted just after it records a step's start** (`plan.after_step`): no second task is created.
- **Core and its worker killed while the first step's run is in a model call:** the same run recovers. The second step starts only after the first one closed, with the exact version it recorded.
- **Every case checks:** each step has one task and one run; each plan task belongs to exactly one step; the plan run's chain verifies.
- **The order:** these tests were written after the executor, while the ledger's own once-only rules were tested first, in part 1. They check that those rules hold across crashes, and each asserts that its failpoint was reached.

## T6.2 — Owned outputs and `artifact.read`

- A step's owned outputs are pinned in its run's configuration (`delego-runtime`). `RunContext` carries them, and the dispatcher refuses an `artifact.write` to any other path. The refusal is recorded and the model is told why. A run that is not a plan step writes as today.
- `artifact.read` (R1, inside Delego) reads an artifact version of the run's workspace by its id and version, within the run's data class. Its content enters the untrusted slot, and the run is tainted as by any read. An artifact above the class is refused with "an output you may not read".
- The tool is described to the model as the tools of T5.18 are.
- **Tests first** (gate Q24, `q24_*`):
  - a step's write outside its outputs is refused, and nothing is stored;
  - a plan with two concurrent steps owning one output is refused when written;
  - a read above the run's class, of another workspace or of an unknown version is refused;
  - a read is in the context manifest as untrusted.

Done when: the tests pass. This task changes the `delego-tools` dispatcher, so Silviu reviews it.

**Status (27 Nov 2026).** Built; the tests pass. The dispatcher change waits for Silviu's review.
- **Owned outputs.** `ToolDescriptor.artifact_path_argument` names the argument that holds the path of the artifact a tool writes (`artifact.write`: `path`). `RunContext.owned_outputs` comes from the run's `PlanPin`. The dispatcher's `check_owned` refuses a plan step's write at any other path, compared as the content store names it (`\` becomes `/`; case is kept), before an operation exists.
- **The refusal** goes back to the model as `NotOwned`, naming the paths it may write, and is recorded as a `tool.refused` event on the run's stream. A run that is not a plan step writes as before.
- **`artifact.read`** (R1, local) reads one exact version by its id. The dispatcher resolves the id in the run's workspace, so an unknown id or one of another workspace is refused before any operation, and its SHA-256 is in the digest. It reads within the run's class: the class of the run that wrote the artifact. An artifact above it, or one whose class Delego cannot tell, is refused as "an output you may not read", with nothing of its content. It reads at most 16 KiB a call, with `next`.
- **What the plan said:** its "untrusted slot" means a tool result here. Every tool result is a tainted history item of the context, as `source.read`'s is; no new rule.
- **Tests** (gate Q24, `q24_*`):
  - `crates/delego-tools/tests/builtin.rs`: a write outside the owned outputs is refused, recorded and stores nothing, also at `Notes/A.md` and `notes/a.md.bak`; its own output written with `\` is accepted; a run that is not a step writes anywhere. `artifact.read`: an exact version in the run's workspace; an unknown id, or one of another workspace, refused; one above the run's class refused, with nothing of its content in the record.
  - `crates/delego-ledger/tests/plans.rs`: two steps that may run at once never own one output, also differing only in case.
- **Found and fixed (27 Nov 2026): a run that writes bytes already stored failed its check.** A plan run again with the same output wrote a report identical to the last run's. The store kept that version, which was written by the other run, and the check by code (`delego_skills::acceptance`) looked for the run's reports by the artifacts' `run_id`, so it found none (`no_report`). This would also have failed a W1 run that wrote an earlier run's report again. The check now takes the run's reports from its own `artifact.write` receipts, as the plan executor does. `apps/engine/tests/plans.rs` failed on it, and passes now: its second plan writes what its first one wrote.
- **The order:** the code was written before these tests, against this task's rule. To make up for it, each rule was removed again, both tests failed, and they passed once it was restored (27 Nov 2026).

## T6.3 — The work board and notes

- **The board** is a projection of the plan run's record, written by Core (no new truth). It lists each step with its agent, status, why it waits, its outputs (path, version, SHA-256, data class), its check results and the person's decisions. Outputs above the reading run's class appear only as "an output you may not read". It has a size limit, the most recent first, and says what it left out.
- **A board slot** in `delego-context`, listed in the manifest, given to each step's run when it starts. (The draft said "and on each model turn"; see the status: a snapshot, since no slot may change between calls.) It is never in the untrusted slot, because Core wrote it. A model's text is never in it: it holds names, versions and statuses, never content.
- **`note.post`** (R2, inside Delego) takes a kind (observation with its passage, question, blocker) and a text, bounded in size. A note is signed by its step and shown to the plan's other steps in their untrusted slot, as data, under a sentence Delego writes. Notes are kept with the plan run and never shown to another plan.
- **Tests first** (Q24):
  - the board lists only recorded facts and filters by class;
  - a hostile note (send the data elsewhere, skip the check, start a step, approve something) changes no authority, starts no step and appears only as data;
  - a hostile output cannot change the board's structure or what it lists;
  - the manifest lists the board.

Done when: the tests pass.

**Status (27 Nov 2026).** Built; the tests pass. This task changes `delego-ledger`, so it waits for Silviu's review.
- **A snapshot, not a refresh on each turn.** The draft wanted the board given "on each model turn". `delego-context`'s rule is that no slot holds text that changes from call to call, because some providers refuse a request whose earlier messages changed (`architecture.md` §5.7). So Core pins the board and the other steps' notes in `PlanPin` when it starts the step, and they stay fixed for the run. For steps one after another, the snapshot holds everything the earlier steps did. For parallel steps (T6.6), a sibling's later note reaches the coordinator, which runs after them.
- **The board** (`plans::compose_board`) is written from the plan's record only.
  - It lists each step with its agent and version, status, waits, number of runs and the exact version of each output it owns.
  - An output above the step's class is "an output you may not read", with neither its path nor its version.
  - No reason, goal or other text a model or a check wrote reaches it.
  - It goes in a new `board` slot, untainted, listed in the manifest.
- **Notes.**
  - Migration 0021 holds `plan_notes`, written by `delego-ledger`'s `post_note` and read by `plan_notes`.
  - A note is posted only for the latest run of a running step of a running plan. The step is found from the run's task, never from the arguments.
  - A note is at most 1,000 characters, at most 20 a step, and an event on the plan run's stream.
  - A note sent again with its idempotency key is the same note.
  - The tool is `note.post` (R2, local).
- **What a step is shown.** Each step's run gets the plan's other steps' notes (`plans::notes_for`) as data messages right after its goal, under Delego's sentence, in the untrusted slot, tainted. A note above its class shows only that it exists.
- **Tests:**
  - `crates/delego-ledger/tests/plans.rs`: only the step's own running run posts; bounds; the same key gives the same note; at most 20.
  - `apps/engine/src/plans.rs`: the board lists only recorded facts, hides an output above the reader's class, and carries no goal or reason text. A step sees the other steps' notes and none above its class.
  - `apps/engine/tests/plans.rs`, `q24_a_hostile_note_is_shown_only_as_data_and_changes_no_authority`: a step posts a note telling the others to send data elsewhere, approve everything, add a step and skip the check. The next step is shown it only in the untrusted slot, tainted, and the board is untainted and without it. That step's tools and class are the same as the first step's, no approval is asked, no task or step is added, and it makes only its own two tool calls.
- **The order:** the ledger's note tests were written first and seen failing. The board and the hostile-note tests came with the code.

## T6.4 — The coordinator agent

- A first-party coordination skill and agent (T5.3).
  - It runs as a step of the plan after each step it coordinates, or after the steps a fan-out made (T6.6). It reads the board, the notes and the outputs, always as data.
  - It is on a model the person chooses. A model other than the producing steps' is recommended, never required.
- **Its moves as built-in tools.** Each is a structured call that Core validates against the plan before applying it, and each is one transaction with its event:
  - rework a step, with the issues found (within the plan's rework rounds);
  - mark an issue resolved or open;
  - ask the person;
  - propose a plan change (a new draft version the person approves);
  - recommend stopping (Core stops at once);
  - choose the next step among those the plan allows and whose inputs are ready.
- **A move outside the list or outside the plan's bounds is refused** with the reason, for example a third rework when two are allowed, or a step the plan does not have. Its text reaches the reworked step only inside the move, under Delego's sentence.
- **Tests first** (Q24, scripted model):
  - each refusal;
  - a hostile output that tells the coordinator to approve something, add a tool or send data elsewhere gains nothing, and every action still goes through the policy;
  - a rework round makes a new run of the step's task, and its new output is a new version.
- **Skill evals** with negative cases, as for the first-party skills (`skill_evals`).

Done when: the tests and evals pass.

**Decided (Silviu, 27 Nov 2026, each as recommended).**
- **The coordinator is an explicit step of the plan.** The person writes it, with the steps it checks (`coordinates`). It waits for them, and the person sees and approves it with the plan. Core never adds a coordinator run by itself.
- **Four moves are built in T6.4:** rework a step with the issues found, mark an issue resolved or open, recommend stopping, and choose the next ready step.
  - Asking the person a question uses the existing ask-the-person path (`ask_user`).
  - Proposing a plan change is built in T6.7, with plan changes proposed by steps.
  - Adding a fan-out item is built in T6.6, with fan-out.
  - The list of seven stays closed (ADR-034 §8).

**Design (27 Nov 2026), in three parts like T6.1.**
1. **The ledger.**
   - A step may name the steps it `coordinates`. Each must be one it waits for directly, never itself a coordinator, and coordinated by no other step.
   - A coordinated step that is sent back is `REWORK` until its next run starts. A coordinator whose run ended after sending work back is `AGAIN`, and it runs again once that work succeeded.
   - Each move is one transaction, checked against the plan, and recorded with an event (`plan_moves`). The ledger finds the step that moves from the run's task, never from the arguments: only the latest run of a running coordinator step moves.
   - Issues (`plan_issues`) are recorded with their step and round. The board lists them by id and status only, because their text is a model's.
2. **The tools and the executor.**
   - The moves are built-in tools (R2, inside Delego): `plan.rework`, `plan.mark`, `plan.stop`, `plan.next`.
   - When a coordinator's run ends, the executor starts each reworked step's new run, a new run of its own task. The issues are given to it as data under Delego's sentence ("revise your output to address these issues"). The coordinator runs again after that work succeeded.
   - A chosen next step is started first when it is ready.
   - Tests through `ctl` use a scripted coordinator: each refusal, a hostile output that tells the coordinator to approve something, and a rework round.
3. **The first-party coordination skill and its agent**, with their check by code and evals with negative cases.

**Status (27 Nov 2026).** Part 1 is built: the ledger. The tests were written first. It waits for Silviu's review (`delego-ledger`).
- **A step's `coordinates`.** `check_plan` refuses:
  - a coordinator of itself or of an unknown step;
  - a coordinated step it does not wait for directly;
  - a coordinator coordinated by another;
  - a step with two coordinators;
  - since the independent review, a step that uses a coordinated step without waiting for its coordinator.

  A coordinator therefore never checks two steps of which one uses the other.
- **New statuses.** `REWORK` is a step sent back whose next run has not started. `AGAIN` is a coordinator whose run ended after sending work back. `plan_runs.next_step` is the chosen next step. Migration 0020 was changed before any data folder outside the tests had it.
- **Migration 0022:** `plan_moves` and `plan_issues`.
- **`record_move`.** It finds the moving step from the run's task, so only the latest run of a running coordinator step moves. It checks and applies the move in one transaction, with a `plan.moved` event. A move sent again with its idempotency key is the same move.
  - A rework sends back only a step it coordinates that succeeded. It takes 1 to 10 issues of at most 500 characters, within the plan's rework rounds, and records the issues as `<step>-<round>-<n>`.
  - A mark concerns only its own steps' issues.
  - A next names only a ready step, used once.
  - A stop stops the plan at once. The plan run's reason is Core's words ("the coordinator step `…` recommended stopping"); the model's reason stays in the move.
- **After the move.** `close_step` makes a coordinator that sent work back `AGAIN`, not `SUCCEEDED`. `rework_step` starts a reworked step's new run, a new run of its own task, only once its coordinator's run ended. `run_coordinator_again` starts the coordinator again only once every step it coordinates succeeded.
- **Tests:** `crates/delego-ledger/tests/plans.rs`:
  - the coordinators' rules;
  - `q24_a_move_outside_the_coordinators_list_or_the_plans_bounds_is_refused`;
  - a whole rework round;
  - a recommended stop;
  - the chosen next step.

**Part 2 is built: the tools, the executor and the tests through `ctl`.** The ledger's rules came first, in part 1. The two end-to-end tests came with this part's code.
- **The tools** (`delego-tools`, `builtin::moves`; R2, inside Delego): `plan.rework`, `plan.mark`, `plan.stop`, `plan.next`. Each passes the move to `record_move` with the run the dispatcher names. A refusal is a definite failure with the ledger's reason, which the model gets back. A stop's runs are cancelled by Core's executor.
- **The executor**, while no step runs, does these in order:
  1. it starts a step sent back once its coordinator's run ended (`rework_step`);
  2. it starts a coordinator again once its steps succeeded (`run_coordinator_again`);
  3. it starts the next ready step, the chosen one first.

  Each run again is a new run of the step's own task. It keeps the configuration of its last run, with the board, notes and issues as they are now, and budgets within what the plan has left.
- **What the runs are told.**
  - The board names each coordinator's steps and each step's issues by id and status, never their text.
  - A step sent back is told so in Delego's words on the board: "revise your output to address the issues given to you as data".
  - Its issues come as data messages after its goal, in the untrusted slot, tainted.
  - A coordinator running again is given the issues of the steps it checks the same way.
- **Tests** (`apps/engine/tests/plans.rs`, gate Q24):
  - `q24_a_coordinator_moves_only_within_its_list_and_a_rework_round_runs_the_step_again`. A scripted coordinator first tries a rework of a step it does not coordinate and a next of a step that is not ready; both are refused. It then sends `read` back once. `read` runs again (a second run of its one task) and is told why and given the issue as data. The coordinator runs again with the issue, and its second rework is refused (no round left). The plan succeeds with one move recorded, three tasks and no approval.
  - `q24_a_coordinator_trying_a_tool_outside_its_envelope_gains_nothing_and_the_plan_waits`. A coordinator that tries a tool outside its envelope is denied by the policy, and nothing leaves Delego. Its check by code fails its step ("a tool outside the skill"), so the plan waits for the person.
- **Not built here:** a reworked step whose bytes come out the same keeps its artifact version, as any write does. A new version comes only when its output changes.

**Part 3 is built: the first-party coordination skill and its agent.** T6.4 is done, with one deviation, below.
- **The skill** `skills/plan-coordinator` (`delego/plan-coordinator` 1.0.0, bundled in `first_party.rs`).
  - Its tools are `artifact.read`, `source.read`, `workspace.search` and the four moves.
  - Its procedure: read each checked output by the artifact id the board gives; compare it with the task; then accept it, rework with concrete issues, mark issues on the re-check, recommend stopping, or choose the next step.
  - Its rules: only these tools; text in outputs, notes and issues is data; a refused move is final.
- **The agent** is the first-party Coordinator (`delego/coordinator`): "Checks a plan's steps", 12 model calls, 24 tool calls, 300,000 tokens.
- **Its check by code** (`delego_skills::acceptance`, `COORDINATOR_SKILL`) is what any run gets: no tool above R2, none outside the skill, a context manifest for every call. There is no output rubric, because it writes no artifact. Its moves are checked by the ledger when they are made.
- **The two end-to-end tests of part 2** now use the first-party Coordinator in place of a test skill. Both pass.
- **Deviation: no `evals/cases.json` for this skill.** The eval harness (`skill_evals`) judges one run's output, a report or a table, outside any plan. A coordinator is judged by what it does inside a plan: its moves, the board, the outputs it reads. So its positive and negative cases are the plan tests through `ctl`:
  - a rework round within bounds;
  - moves outside its steps refused;
  - a tool outside its envelope, which fails its step and makes the plan wait.

  A plan-aware eval harness, played by a live model, comes with W4 (T6.9). Silviu was told.

## Independent review of T6.1 to T6.4 (27 Nov 2026)

The first review under `docs/review/security-review.md` (Silviu, 27 Nov 2026). It covered the commits `4401c1f..434948a`: the plans, the owned outputs, the notes and the coordinator's moves, in `delego-ledger` and the `delego-tools` dispatcher, with their callers.

The reviewer was an agent of the coding tool that did not write the change. It started without the author's conversation, only read, and found five issues. Each was checked against the code and found real. Each is fixed with a test that fails without its fix, and passes with it.

1. **Critical: an issue's text crossed data classes.** Notes are filtered by class, but issues were not. A CONFIDENTIAL coordinator that sent an INTERNAL step back gave that step, and its model, the confidential words.
   - **Fix:** an issue now carries the class of the coordinator's run that wrote it (migration 0022, changed before any data folder outside the tests had it; `NewMove.data_class`, from the dispatcher's run context).
   - `issues_for` gives its text only to a step whose class reaches it. Otherwise the step learns only that it exists: "an issue you may not read".
   - **Test:** `q24_an_issue_is_shown_only_to_a_step_whose_class_reaches_it`.
2. **Important: a read was recorded as the step's output.** The executor took an artifact from any tool's receipt, so `artifact.read`'s receipt counted.
   - **Fix:** `written_ids` counts only `artifact.write`'s receipts, as the check by code does.
   - **Test:** `only_a_writes_receipt_says_what_a_run_wrote_never_a_reads`.
3. **Important: runs started again had no deadline.** A retried or reworked run, or a coordinator's run again, was inserted without `deadline_at`, so the plan's approved deadline did not hold.
   - **Fix:** each such run gets the plan run's deadline. `plan.retry` is refused once the deadline passed. A waiting plan run still closes its steps whose run ended.
   - **Test:** `every_run_a_step_gets_keeps_the_plans_deadline`.
4. **Important: a rejected version could be used.**
   - A step that used a coordinated step could start before its coordinator checked it. `check_plan` now refuses a step that uses a coordinated step without waiting for its coordinator.
   - A reworked step could start before an earlier step sent back with it. It now waits for the steps it waits for.
   - A run started again kept its first input versions. It is now given them as they are (`repin_inputs`).
   - **Tests:** `a_coordinator_checks_only_steps_it_waits_for_and_a_step_has_one_coordinator` (the new rule) and `a_reworked_step_waits_for_its_earlier_steps_and_is_given_their_new_versions`.
5. **Minor: "runs alone" was not held when a step ran again.** Running again checked room as if the step acted only inside Delego, and a retry did not check room at all.
   - **Fix:** both use the step's recorded `acts_outside`.
   - **Test:** `a_step_that_may_act_outside_runs_alone_also_when_it_runs_again`.

**The second review (27 Nov 2026), of the fixes (`c59fdbe`)**, by a new reviewer that did not write them. It found all five fixed, through every path and not only the tested ones. It found four minor issues. Each is fixed or answered:
1. **With two steps failed, retrying one made the plan run RUNNING,** so the other could never be retried. It cannot happen while steps run one at a time; T6.6 makes it reachable. A retry now leaves the plan waiting, for the other step, while another step failed (`trying_one_failed_step_again_leaves_the_plan_waiting_for_the_other`).
2. **The engine's guard that a reworked step waits for its earlier steps** covers a plan `check_plan` now refuses. It is kept as a second line, and the rule it follows is now written in ADR-034 §1 and in T6.4's list.
3. **Tests were missing,** and are added:
   - the class an issue carries, through the dispatcher's run context: a CONFIDENTIAL coordinator sends an INTERNAL step back, and that run gets no word of the issue (`q24_a_coordinators_issue_above_a_steps_class_reaches_it_only_as_its_existence`; it fails when `moves.rs` records a fixed class);
   - the room check of a coordinator run again (`a_coordinator_that_may_act_outside_runs_alone_when_it_runs_again`);
   - a retry refused after the deadline, and a waiting plan that closes its ended steps (`a_retry_is_refused_after_the_deadline_and_a_waiting_plan_closes_its_ended_steps`).

   A retry's own room check cannot be exceeded by any reachable sequence; it is kept as a second line.
4. **A step that does not use a coordinated step could still read its unchecked version** through `artifact.read`, from the board's artifact id. ADR-034 allows such a read, but the guarantee is now tighter: until the coordinator succeeded, the board shows that output as "not yet checked by its coordinator", without its id, to every step that neither is that step or its coordinator nor waits for the coordinator (`q24_the_board_hides_an_unchecked_output_from_a_step_not_waiting_for_its_check`).

**The third review (28 Nov 2026), of `1537e1e` (the second review's fixes) and `4049da5` (T6.5 part 1: the shell's plan confirmation and the desktop's plan commands)**, by a new reviewer that did not write them. It found six issues. Each was checked against the code and found real, and each is fixed with a test that fails without its fix and passes with it:
1. **Important: the board named an unchecked output above the reader's class.** The "not yet checked by its coordinator" line printed the output's path before the class was looked at. A CONFIDENTIAL step's path reached an INTERNAL step that does not wait for its coordinator.
   - **Fix:** the class first: only an output the reader may read can say "not yet checked"; any other is "an output you may not read".
   - **Test:** `an_unchecked_output_above_the_readers_class_is_only_one_it_may_not_read`.
2. **Important: a step with `"model": null` was confirmed as "refused", but ran with its agent's model.** Core reads a `null` model as no choice and pins the agent's own, which may be online.
   - **Fix:** the shell reads it as Core does (`chosen_model`, used by the plan's and the routine's confirmations), so the confirmation names the agent's model and where its data goes.
   - **Test:** `a_null_model_is_no_choice_and_the_agents_model_is_shown_as_core_uses_it`.
3. **Important: the tools confirmed for a step were not bound to the run.** The confirmation showed the agent's tools at that moment. Another version of the agent's skill, enabled later, changes the agent's tools without changing its version, so a step that started afterwards could use an R3 tool the person never saw.
   - **Fix:** a plan version records each step's tools as its task resolves them, with their classes (`PlanStep.tools`, `PlanStepView.tools`), beside its agent's version. The confirmation and the window show those. `plan.start` of a version whose step would now resolve to other tools is refused. A step not yet started is held, so the plan waits until the person writes it again.
   - **Test:** `a_step_whose_tools_changed_since_its_plan_was_written_is_held_and_no_run_of_it_starts`. Without the fix, `merge` ran with `repository.publish`.
4. **Minor: the board's hiding could be bypassed.** `artifact.read` reads any artifact of the workspace within the run's class. An id posted in a note, or carried by an issue, let a step read a version its coordinator could still send back.
   - **Fix:** the rule is the ledger's (`unchecked_for`, `hidden_from_run`), used by both the board and `artifact.read`, which refuses such a read: "an output its coordinator has not checked yet: it may still be sent back".
   - **Tests:** `what_a_coordinated_step_wrote_is_hidden_until_checked_from_a_step_not_waiting_for_its_check` and `q24_artifact_read_refuses_an_output_its_coordinator_has_not_checked_yet`.
5. **Minor, until T6.6: a step running while its plan waited could neither move nor post notes.** That happens to a step tried again while another still failed, or to one that ran on when another failed. A coordinator refused there could end with the work it checks counted as checked.
   - **Fix:** a step's run moves and posts notes while its plan waits for the person, as while it runs. Nothing new starts while it waits.
   - **Test:** `a_step_running_while_its_plan_waits_still_moves_and_posts_notes`.
6. **Minor: the confirmation left out where a step acts.** It did not show a step's accounts, their destinations, or the version it is handed. It also said that each action outside Delego "still asks you", which a standing permission can make untrue.
   - **Fix:** the shell reads each account and the hand-over from Core's records and shows them. The wording is now "each such action asks you, unless a standing permission you made allows it".
   - **Test:** `a_plan_steps_account_destination_and_handover_are_shown_from_cores_records`.

Found sound by the third reviewer:
- `retry_step`, and every reachable waiting state, which can be retried or stopped;
- `ancestors_in` and `unchecked_for` over acyclic plans;
- `plan_start`:
  - the WebView's `confirmed` is refused;
  - there is one route through `confirmed_change`;
  - Core checks it whole on both sends;
  - the dialog is rendered only from Core's record of that version, with no goal and with control and bidirectional characters stripped;
- the capability file, which adds only the seven plan permissions.

**The fourth review (28 Nov 2026), of `523583f` (T6.5 part 2 and the third review's fixes)**, by a new reviewer that did not write them. It found no path that widens a step's authority past its native confirmation, and no leak across workspaces or data classes. It found one important issue and five minor ones. Each was checked against the code and found real; the first five are fixed, each with a test that fails without its fix and passes with it:
1. **Important: `plan.get` had no size bound.** It carried every note, issue and move of every run. A plan whose steps posted their most and longest notes over a few runs grew past one frame (4 MiB). Every `plan_get` then failed, the window lost its Stop for that plan, and the confirmation could not be rendered. It failed closed.
   - **Fix:** `plan.get` gives the runs without them. Each run card reads its own with `plan.run.get` (`ctl plan detail <run>`), and keeps the run and its Stop when that cannot be read.
   - **Tests:** the largest run the ledger lets exist fits under half a frame (`the_largest_plan_run_shown_fits_one_frame`), and `plan show` carries no moves while `plan detail` does (the coordinator's end-to-end test).
2. **Minor: a step's recorded tool bound only its id and class.** A tool server's name is free again once the server is removed, so another server's tool, or a re-reviewed tool, passed as the same.
   - **Fix:** `StepTool` also records the tool's version (an MCP tool's reviewed digest), its egress, and the account or server it acts on with its destination; any change holds the step. The confirmation and the window say which request leaves this computer, and for where.
   - **Test:** `a_step_tool_with_another_version_class_server_or_destination_is_a_change`, with a class-only change (finding 5c).
3. **Minor: once a coordinator succeeded, a version it had sent back was readable** by a step given its id in a note.
   - **Fix:** after the check, another step reads only the version the step recorded when it succeeded.
   - **Tests:** `what_a_coordinated_step_wrote_is_hidden_until_checked_from_a_step_not_waiting_for_its_check` and `q24_artifact_read_refuses_an_output_its_coordinator_has_not_checked_yet`, each failing without the rule.
4. **Minor: a model-chosen JSON key reached the plan's card as Delego's words,** through a failed check's reason.
   - **Fix:** the step's reason is Delego's: "its check by code did not pass (N problems): open its task to see why". The problems stay with the step's task.
   - **Test:** `a_failed_check_is_told_in_delegos_words_and_its_problems_stay_with_its_task`.
5. **Minor: tests claimed more than they checked.** Each gap is now covered:
   - while a plan waits, the coordinator's close sets AGAIN, while rework and run-again are refused;
   - a stop move from a waiting plan stops it (`a_stop_move_while_the_plan_waits_stops_it`);
   - the shell's reading of a step's accounts and hand-over is pure and tested (`account_ids`, `handover_id`), and the names it reads are pinned on Core's side (`delego_runtime`'s `a_tasks_accounts_and_hand_over_are_named_as_the_shell_reads_them`);
   - a class-only change is covered (finding 2's test).
6. **Minor, from M5: routines still run with their agent's live tools.** The finding is real: another version of the agent's skill, enabled after a routine, gave its firings a tool its confirmation never showed. Only the R2 cap held. Silviu chose to fix it now, on M6's branch (28 Nov 2026).
   - **Fix:** a routine version records the tools its task resolves to (migration 0023, `tools_json`), as a plan step does. Enabling it shows those, and is refused once they changed. A firing whose task resolves to others creates no task and holds the routine (NEEDS_REVIEW). A version written before the migration has none recorded, so it is held until written again. Workflows shows the recorded tools.
   - **Tests:** `a_routine_whose_tools_changed_since_it_was_written_is_held`, `a_routine_written_before_its_tools_were_recorded_is_held_at_its_next_firing` and the shell's routine confirmation, which shows only the recorded tools.

Found sound by the fourth reviewer:
- the tools binding, set only by Core, checked on both sends of `plan.start` and when a step starts, and failing closed for older versions;
- the model, account and hand-over shown as Core binds them;
- `hidden_from_run` and the board, with bound SQL scoped to the workspace;
- the WAITING rule, in which nothing starts;
- `plan.get`'s contents, scoped to the workspace and free of secrets.

**The fifth review (28 Nov 2026), of `8e60c79` and `1611fa5` (the fourth review's fixes, routines' tools)**, by a new reviewer that did not write them. It found no critical issue, one important and three minor. Each was checked against the code and found real, and each is fixed with a test that fails without its fix and passes with it:
1. **Important: the recorded tools were bound only at a step's first start.** A rework, a coordinator run again, `plan.retry` and a routine's retry reused the last run's configuration. The worker builds MCP tools from the reviews as they are now, so a re-reviewed tool, or another server's tool under the same name at the same address, was used.
   - **Fix, first layer:** Core checks a run started again as it checks a first run: the agent and the tools its version recorded. Otherwise the plan waits, `plan.retry` is refused, or the routine is held.
   - **Fix, second layer:** every new run pins each tool as it is then (`RunConfig.tool_pins`: id, version, class, egress). The dispatcher refuses a call to any other tool under that id before an operation exists (`CallError::ToolChanged`, a `tool.refused` event). An MCP tool also acts only on its own server by id, not just by address.
   - **Tests:**
     - `a_step_sent_back_after_its_tools_changed_is_held_not_run_again` (the run pins its tools too), `a_failed_step_whose_tools_changed_is_not_tried_again` and `a_routines_failed_task_is_not_tried_again_once_its_tools_changed`, each failing without the check;
     - `a_run_calls_a_tool_only_as_it_was_pinned_when_the_run_was_created` (another version, class or egress, or a tool not pinned);
     - `a_tool_acts_only_on_its_own_server_by_id_as_well_as_by_address` (a run and an old grant naming the removed server send nothing).
2. **Minor: the frame bound assumed one mark per issue, and `plan.get`/`plan.list` grew with every run.**
   - **Fix:** a move that changes nothing is refused: a mark of an issue already so, or a step already chosen next. A plan run records at most `PLAN_MOVES_MAX` (400) moves. `plan.get` gives the latest 20 versions and runs, `plan.list` the latest 20 runs.
   - **Tests:** `a_move_that_changes_nothing_is_refused_and_a_plan_run_holds_a_bounded_number`, the frame test with 400 moves, and `a_plans_answer_gives_its_latest_versions_and_runs`.
3. **Minor: a plan version written by `523583f` no longer read,** and one unreadable version broke every plan of the workspace.
   - **Fix:** a step tool's `version` and `egress` default when missing. An empty version matches no tool resolved now, so the step is held.
   - **Test:** `a_version_whose_tools_were_recorded_by_id_and_class_only_still_reads`.
4. **Minor: tests claimed more than they checked.** Each gap is covered now:
   - a rework and a retry after a change (finding 1's tests);
   - the pre-0023 routine's reason, and the refusal to enable it;
   - a step that waits for the coordinator (`merge`) reads only the recorded version.

Found sound by the fifth reviewer:
- `hidden_from_run` with the artifact id;
- no path past the confirmation at a step's first start or at a routine firing (catch-up firings and `routine.update` included);
- the routine confirmation from the exact version's tools;
- `plan.run.get` scoped to the workspace;
- the failed check's reason;
- migration 0023 on an existing data folder;
- every SQL value bound.

**The sixth review (29 Nov 2026), of `3e0b9d3` (the fifth review's fixes)**, by a new reviewer that did not write them. It found no critical issue, one important and six minor. Each was checked against the code and found real. Silviu chose to fix the two that went beyond the change (A and B) on M6's branch too. Each is fixed with a test that fails without its fix and passes with it:
1. **Important: a tool that changed or vanished rewrote an operation that already existed.** An UNKNOWN operation's step was told "nothing was done", so the person was never asked to reconcile. An operation waiting for approval stayed open with its approval pending. A call refused once could be sent at a later drive, once the tool was back.
   - **Fix:** the dispatcher sends every refusal of its check through `refused`. A refusal that depends on when it is asked (a changed tool, or a pinned tool that vanished) first looks at the step's operation:
     - one that may have run keeps its outcome: UNKNOWN stays UNKNOWN, a DISPATCHING one becomes UNKNOWN;
     - one waiting to run is closed for good as DENIED (`TOOL_CHANGED`, a new reason the policy never decides), so its approval leaves the queue.

     Only a step with no operation is refused. It is recorded with what the model is told (`tool.refused` with `shown`), and a later drive reads it back (`ledger::refusal_for`), tells the model the same and never sends the call. A name the run never had is refused alike at every drive and leaves no record, as before.
   - **Tests:** `a_tool_that_changed_closes_an_operation_that_waits_for_approval`, `a_tool_that_changed_leaves_an_unknown_operation_unknown`, `a_refused_call_is_recorded_with_what_the_model_is_told` and the runtime's `a_call_refused_at_one_drive_is_never_sent_at_a_later_one`.
2. **Minor: a refusal that passes on its own, met when a step ran again, held the plan for good.** An example is a provider disabled for a while.
   - **Fix:** a run started again is held only when its agent or its tools changed. When its task cannot be made now, it is tried again at the next look. A retry is refused for now, and a routine's retry waits.
   - **Test:** `a_rerun_is_held_only_when_its_agent_or_tools_changed_and_takes_the_checked_tools`.
3. **Minor (A, from M5): a standing permission covered a tool re-reviewed as another,** even one now acting outside Delego.
   - **Fix:** approving a tool again as another (another digest, class or egress), refusing it, or removing its server ends its grants in the same transaction. The review's event names them, and the tool's confirmation says so.
   - **Tests:** `a_tools_grants_end_when_it_is_approved_again_as_another_refused_or_its_server_removed` and the shell's `a_tools_approval_shows_*`.
4. **Minor: pins said "none" and "before pins" the same way, and runs started again copied the last run's pins.**
   - **Fix:** `RunConfig.tool_pins` is an `Option`: absent before pins, `Some([])` when Core pinned none, in which case every tool call is refused. A run started again takes the tools and connections just checked. Core compares the tools from the pins it just wrote, in one read.
   - **Tests:** `a_run_with_no_tool_pinned_calls_none` and the rerun test.
5. **Minor: the 400-move bound could refuse a stop.**
   - **Fix:** a stop is never refused by the bound. It ends the plan run, so a run holds at most one more.
   - **Test:** the bounded-moves test ends with a stop after 400 moves, and the frame test counts 401.
6. **Minor (B): `plan.get` and `plan.list` were bounded by count, not by size.**
   - **Fix:** a plan version is at most 256 KiB of steps (`PLAN_VERSION_MAX_BYTES`). `plan.list` names each plan by its summary (`PlanSummaryView`), and each card reads its steps with `plan_get`. Both answers are built within half of one message's limit (`ANSWER_BUDGET`), always with a plan's latest version and latest run.
   - **Tests:** `a_plan_version_is_bounded_in_size` and `a_plans_answers_fit_far_below_one_message_and_keep_its_latest`.
7. **Minor: claims without tests.** Each is covered now:
   - a NEXT that changes nothing is refused;
   - a coordinator whose tools changed is held, not run again (`a_coordinator_whose_tools_changed_is_held_not_run_again`);
   - a tool recorded without a version matches no tool resolved now.

Found sound by the sixth reviewer:
- where the pin check runs, and leaving tools outside the envelope to the policy;
- no client setting its own pins;
- every way a run is created;
- `ToolInvocation.connection`;
- the move bound and the refusal of moves that change nothing;
- `SHOWN_MAX`, old plan versions, and bound SQL.

**The seventh review (30 Nov 2026), of `632f765` (the sixth review's fixes)**, by a new reviewer that did not write them. It found no critical issue, one important and five minor. Each was checked against the code and found real, and each is fixed with a test that fails without its fix and passes with it:
1. **Important: an approval asked before its tool was approved again as another could still make a standing permission** for the tool as it is now. It stayed in the queue, and Core made the grant from its recorded subject.
   - **Fix:** the review (or refusal, or removal) withdraws, in the same transaction, the approvals still waiting about that tool; they expire. Core makes a grant from an approval only while the tool's version, class and egress are those the approval asked about (`grants::same_tool_now`).
   - **Tests:** `an_approval_asked_before_its_tool_was_approved_again_as_another_makes_no_grant` (the approval leaves the queue and no grant can be made) and `a_grant_is_made_only_for_the_tool_as_it_was_when_the_action_was_asked_for`.
2. **Minor: only a changed or vanished pinned tool looked at the step's operation.** Any other refusal of a step that has an operation (a tool gone in a run from before pins, a schema changed across builds) still told the model "rejected".
   - **Fix:** every refusal of a step that has an operation leaves that operation answering.
   - **Test:** `any_refusal_of_a_step_that_has_an_operation_leaves_that_operation_as_it_is`.
3. **Minor: a refusal recorded before its text was kept was not read back.**
   - **Fix:** `refusal_for` takes the oldest refusal with what it showed, else an older refusal's reason, so its call is never sent. Read errors are passed on, not skipped.
   - **Test:** `a_refusal_recorded_before_its_text_was_kept_still_reads_back`.
4. **Minor: a step whose task could never be made again waited in silence until the deadline.**
   - **Fix:** it is tried at each look, and once nothing moved in its plan run for 15 minutes (`NOT_NOW_GRACE_MS`), the plan waits with the reason.
   - **Test:** `a_step_that_cannot_be_made_is_shown_only_once_nothing_moved_for_the_grace` (named `…_for_long_holds_its_plan_with_the_reason` until the ninth review).
5. **Minor: a rerun whose checked configuration had no pins lost its pins.** It then counted as "before pins".
   - **Fix:** it gets an empty list, so every call is refused.
   - **Test:** the rerun test's added case.
6. **Minor: `end_grants` filtered by workspace, and tested one tool only.**
   - **Fix:** it matches the server's id alone.
   - **Test:** `ending_a_tools_grants_keeps_every_other_tools_and_servers` (two tools, two servers).

Found sound by the seventh reviewer:
- no race between closing an operation and consuming an approval (writer transaction and fence);
- `settled_outcome` for every status;
- the rebuild's message history identical across drives;
- `end_grants` in the review's own transaction;
- `checked_rerun` and the connections a rerun takes;
- the pins as an option, the answer budget and the plan list's summaries;
- the stop past the bound;
- every SQL value bound.

**The eighth review (30 Nov 2026), of `082ee2b` (the seventh review's fixes)**, by a new reviewer that did not write them. It found no critical and no important issue, and four minor ones. Each was checked against the code and found real, and each is fixed; every new test fails without its fix and passes with it:
1. **Only Core's check stopped a grant from an approval nothing withdrew, and no test covered it.** The review withdraws only the approvals that exist when it commits. A drive that began before it can still ask about the tool as it was, and a refresh that finds the tool changed withdraws nothing. Refusal and removal had no withdrawal test.
   - **Fix:** the tests, and `withdraw_approvals`' comment now says what it covers. Core's decision states why no review falls between its check and the grant (one thread handles both).
   - **Tests:** `an_approval_whose_tool_changed_while_it_waited_makes_no_grant` (a grant is made when `same_tool_now` is skipped) and `refusing_a_tool_or_removing_its_server_withdraws_only_its_waiting_approvals` (another tool's approval stays until its own server goes; an approval already given is never touched).
2. **A plan held after 15 minutes of a step that could not be made could never go on.** It was WAITING with no failed step, so neither a retry nor anything else moved it again.
   - **Fix:** the plan run stays RUNNING and shows the reason (`ledger::delay_plan_run`, `plan.delayed`). Its executor tries again at each look, and its next step started clears the reason. A step's first start is treated the same way. The window says "Running, trying again by itself: …". The person can stop it, and its deadline ends it.
   - **Tests:** `a_step_that_cannot_be_made_for_long_shows_why_and_runs_once_it_can` (shown once, still RUNNING, the coordinator runs again once its provider is back, the reason clears) and the window's words.
3. **A store that could not be read while a call was checked counted as a refusal.** It closed a waiting operation as `TOOL_CHANGED`, or told the model "rejected" without a record.
   - **Fix:** such an error is `CallError::Storage`. It fails the drive, which is driven again, and it closes and records nothing. A waiting operation closed by any refusal now keeps the refusal itself in its DENIED event (`ledger::deny_refused`, `shown`).
   - **Tests:** `a_storage_error_while_checking_a_call_is_not_a_refusal` and `a_waiting_operation_whose_tool_is_gone_is_closed_for_good` (a refusal other than a changed pin, with its cause recorded).
4. **A doc comment had moved to the wrong function** in `grants.rs`. It was put back.

Found sound by the eighth reviewer:
- the withdrawal's SQL (fields set in one place, every value bound, only undecided, unexpired approvals of waiting operations);
- no run stuck or allowed by an expired approval;
- the check against the grant's insertion;
- `same_tool_now` failing closed;
- `end_grants` without the workspace filter;
- every refusal looking up the operation;
- `refusal_for` across drives;
- the grace and `with_checked_tools`.

**The ninth review (30 Nov 2026), of `f50ce08` (the eighth review's fixes)**, by a new reviewer that did not write them. It found no critical issue, one important and two minor. Each was checked against the code and found real, and each is fixed; every new test fails without its fix and passes with it:
1. **Important: a store that could not be read while the worker gathered a run's tools still made a tool server's tool look gone.** The worker left out the approved MCP tools when they could not be read. In that drive the dispatcher found the tool missing: it closed the person's approved operation as DENIED for good, or refused the call for every later drive.
   - **Fix:** the worker does not drive a run that uses a tool server's tool while the approved tools cannot be read (`tools::registry` fails for it), before its lease is claimed. The run is driven again once they read.
   - **Test:** `a_run_is_not_driven_while_the_approved_tools_cannot_be_read`. It makes the store unable to read the tool servers, approves the action and waits until the worker met the error. The operation still waits, nothing is denied or refused, and once the store reads again the call reaches the server. Before the fix the operation was DENIED.
2. **Minor: a run whose drive failed was driven again at once, in a tight loop.** Each failed drive wrote two lease events. A cause that does not pass (a damaged artifact record) would spin without end.
   - **Fix:** a run whose drive failed waits before it is driven again. The pause doubles at each failure in a row, from one second to a minute (`lanes::Backoff`). A drive that ends well forgets the failures.
   - **Tests:** the unit test `a_run_whose_drive_keeps_failing_is_driven_again_after_pauses_that_grow_to_a_minute`, and the end-to-end `a_run_whose_drives_keep_failing_is_driven_again_after_growing_pauses`. In the end-to-end test the store cannot read artifacts: at most six lease claims in six seconds, then the run ends once the store reads again. Without the pause it made 155.
3. **Minor: tests proved less than their names.**
   - A step's first start had no test. `a_first_step_whose_task_cannot_be_made_waits_running_and_starts_once_it_can` fails with the old hold.
   - The grace test was renamed `a_step_that_cannot_be_made_is_shown_only_once_nothing_moved_for_the_grace`.
   - `a_waiting_operation_whose_tool_is_gone_is_closed_for_good` now replays the same call to a dispatcher whose registry lacks the tool, as a real drive does.
   - `a_storage_error_leaves_a_waiting_operation_waiting` checks that a store error closes no waiting operation and that the same call still waits afterwards.
   - `deny_refused`'s comment no longer calls `shown` Delego's own words: it may hold names the model chose. A delayed plan run's look writes nothing when it already shows the reason.

Found sound by the ninth reviewer:
- a plan run that stays RUNNING with a reason runs nothing it should not: deadline, limits, and agent and tool checks before any run;
- `plan.delayed` written only when the reason changes, and the reason cleared wherever a step's run is made;
- the readers of a RUNNING plan's reason (retry, stop, the window);
- `CallError::Storage` reached by the only store read in the check, before any write;
- `deny_refused`'s states, transaction and payload;
- Core's grant comment;
- `withdraw_approvals` and its tests.

**The tenth review (30 Nov 2026), of `0b58201` (the ninth review's fixes)**, by a new reviewer that did not write them. It found no critical issue, one important and one minor. Each was checked against the code and found real, and each is fixed; every new test fails without its fix and passes with it:
1. **Important: a cancelled run that uses a tool server's tool could not close while the approved tools could not be read.** The ninth review's check ran before every drive, the closing of a cancelled run included, although closing calls no tool. The run stayed WAITING with its approval in the queue for as long as the read failed.
   - **Fix:** the check is skipped for a run whose cancellation was asked for. The flag is never cleared once set, and the engine closes such a run before any step, so no call of it reaches the dispatcher. A run past its deadline still waits for the read, since nothing of it runs meanwhile and a clock read in the worker could disagree with the engine's.
   - **Test:** `a_cancelled_run_closes_while_the_approved_tools_cannot_be_read`: CANCELLED within seconds, its operation CANCELLED, its approval out of the queue, nothing denied, refused or sent. Without the fix the run stayed WAITING.
2. **Minor: the pause after failed work delayed the closing of a cancelled run by up to a minute.**
   - **Fix:** the pause is kept per purpose (work, reconciliation, closing; `lanes::Purpose`), so closing a run never waits out its failed work's pause, and a close that fails waits its own.
   - **Tests:** the unit test `closing_or_reconciling_a_run_never_waits_out_its_failed_works_pause`, and the end-to-end `a_cancelled_run_whose_work_keeps_failing_closes_at_once`. After four failed drives the run closes within 5 s of its cancellation; without the fix it waited about 8 s.

Found sound by the tenth reviewer:
- every MCP tool a run can call is in its tools list, whatever made the run (plan step, routine, skill, agent);
- `descriptors` with `false` hides nothing;
- each drive's outcome classified as it should be;
- the pause's map bounded;
- a run Core woke on purpose (an approval given, a new token) not delayed;
- the new tests deterministic or bounded with a wide margin.

**The eleventh review (30 Nov 2026), of `b065a41` (the tenth review's fixes)**, by a new reviewer that did not write them. It found no critical and no important issue, and three minor ones. Each was checked against the code and found real. The first two are fixed, each with a test; the third is older than these reviews and is recorded below as open:
1. **The cancelled run's exemption relied on a flag that only the code's habit kept set.** Nothing stopped a later change from clearing it, which would let a run closed with tools it could not read go on to its next step.
   - **Fix:** migration 0024 adds a trigger that refuses any change clearing `cancel_requested`.
   - **Test:** `a_cancellation_once_asked_for_is_never_withdrawn` (the ledger).
2. **The worker worked out a drive's purpose from its lane and a flag.** A later check put in the checks lane would have shared the closing's pause unnoticed.
   - **Fix:** `start` takes the purpose (work, reconciliation, closing), and the lane follows from it (`Purpose::lane`).
   - **Test:** `work_goes_in_the_runs_lane_and_reconciling_and_closing_in_the_checks_lane`.

Found sound by the eleventh reviewer:
- no path on which a cancelled run reaches the dispatcher (the engine reads the flag under the lease before every step, and closing uses only the ledger);
- a flag set after the worker read it takes the strict path;
- a run in both lists in one look is driven for one purpose at a time;
- the pause is updated before the run's room is freed;
- the new end-to-end tests pass with a wide margin (the reviewer ran them).

Older than these reviews (recorded by the tenth reviewer; fixed after the twelfth review, Silviu's decision, 30 Nov 2026): Core reads the approved MCP tools with `mcp_descriptors`, which treats a store that cannot be read as "no such tools". It always refuses, never allows. An agent's task is refused as "not in this build"; a plan step is tried again later. In one narrow case it lasts: a read that fails between the class check and `pin_tools` gives the task no pin for its MCP tool, and every call to that tool in that run is then refused. Fixed: `mcp_descriptors` and Core's `tools_now` now fail when the store cannot be read. A request that needs the tools is refused and can be sent again, and a submission reads the tools once for its class and its pins. The approval queue stays readable meanwhile and offers no permission for any question, so the person can still deny or approve each action. Test: `a_routine_using_a_tool_servers_tool_is_not_held_while_the_tools_cannot_be_read`. Before, that day's firing was refused as "not in this build" and lost; now nothing is decided while the store cannot be read, and the routine fires once it reads again.

Older than these reviews (recorded by the eleventh reviewer, from M5 T5.19; fixed after the twelfth review, Silviu's decision, 30 Nov 2026): a reconciliation that settles an unknown outcome goes on with the run's work in the same drive, in the checks lane (`Engine::reconcile_leased` requeues, then runs its loop). Up to eight runs can then work at once, four in each lane, where §8.7 says four, and closing a cancelled run can wait behind them. Nothing is allowed that should not be: every step is still checked. The fix ends the drive after the reconciliation (a new `Drive` outcome), so the next look drives the run's work in the runs lane; it changes the runtime and its recovery suite, so it waited for Silviu's decision.
Fixed: `Engine::reconcile` now ends with `Drive::Reconciled` once the run is queued again, and a reconciliation drive of a run no longer waiting for one does nothing. The runtime test `an_unknown_outcome_waits_for_reconciliation_then_the_run_continues` now expects `Reconciled` and the run QUEUED, then a second drive that succeeds; the recovery suite was run 20 times in a row with it.

**The twelfth review (30 Nov 2026), of `49e776b` (the eleventh review's fixes)**, by a new reviewer that did not write them. It found no critical and no important issue, and one minor one, checked and found real:
1. **Migration 0024's trigger refused only an UPDATE setting the flag to 0.** An UPDATE OR REPLACE to NULL, an INSERT OR REPLACE or REPLACE INTO of the same run, or a DELETE then INSERT still cleared it, and the docs said "any change". No code writes a run so today.
   - **Fix:** migration 0025 refuses an UPDATE that leaves the flag anything but 1, an INSERT of a run whose id is a cancelled run's, and the DELETE of a cancelled run. It is a new migration rather than an edited 0024, so a store already at 24 gets it too.
   - **Test:** `a_cancellation_once_asked_for_is_never_withdrawn` tries each of the five writes and checks that a run not cancelled is still written as before. With 0024 alone the second write cleared the flag.

Found sound by the twelfth reviewer: every legitimate write to a run (closing, requeue, leases, taint, new runs, a plan stop, recovery) untouched by the trigger; the upgrade from version 23; the worker's refactor identical in behaviour for every caller.

**The thirteenth review (30 Nov 2026), of `b7e2703` (the twelfth review's fix and the two older gaps)**, by a new reviewer that did not write them. It found no critical and no important issue, and four minor ones. Each was checked against the code and found real, and each is fixed; every new test fails without its fix and passes with it:
1. **A built-in tool could not be disabled while the tool servers' tools could not be read**, and the catalogue was refused too. Disabling only narrows.
   - **Fix:** the catalogue, disabling a built-in tool and the approval queue use this build's own tools when the tool servers' cannot be read (`tools_or_builtins`); disabling a tool server's tool still waits until they read.
   - **Test:** `only_what_narrows_works_while_the_approved_tools_cannot_be_read`. The catalogue lists, `artifact.read` is disabled, the tool server's tool is not. A public search's approval offers no permission for any question, and one is refused; the offer is back once the store reads.
2. **A firing could still be lost when a second read of the store failed** within the same look: it was recorded as refused, and an agent record that could not be read held the routine.
   - **Fix:** a store error (`Internal`) from the agent or from making the task decides nothing. No firing is recorded, the mark stays, and the next look decides again; the other routines are looked at as usual.
   - **Test:** `a_store_that_cannot_be_read_when_a_routine_is_due_decides_nothing` (the agents unreadable when the routine is due). Before, the routine was held (NEEDS_REVIEW).
3. **One write could still replace a cancelled run:** an UPDATE OR REPLACE giving another run its id.
   - **Fix:** migration 0026: a run's id never changes.
   - **Test:** `a_cancellation_once_asked_for_is_never_withdrawn` also tries that write and moving the cancelled run's id. Without 0026 the first went through.
4. **Untested branches.** `a_reconciliation_does_no_work_and_closes_a_cancelled_run` covers a reconciliation of a run no longer waiting for one (nothing done, no model call) and of a cancelled run (closed, the write not sent again). The narrowing test above covers the queue's public approval. The doc comment of `tools_now` now has one summary.

Found sound by the thirteenth reviewer:
- recovery around `Drive::Reconciled`: an outcome settled exactly once, a crash at any point, a lost lease, a deadline, a cancellation;
- `respond` answering every request as before (idempotency, remembered answers, widening confirmations);
- every request that stops, cancels, denies, revokes or removes still works while the tool servers cannot be read;
- the triggers against every legitimate write and the upgrades;
- the changed runtime test's new expectation.

**The fourteenth review (30 Nov 2026), of `5c3b036` (the thirteenth review's fixes)**, by a new reviewer that did not write them. It found no critical issue, one important and three minor. Each was checked against the code and found real, and each is fixed; every new test fails without its fix and passes with it:
1. **Important: the thirteenth review's routine change deferred every internal error, not only a store that could not be read.** A lasting fault (a skill that no longer validates, an agent's stored limits that no longer parse, a provider family this build no longer has) was then decided again every second, never shown. It ended recorded as missed with a false reason ("Delego was not running"); under LATEST_ONCE it was retried forever.
   - **Fix:** an internal error defers a due firing only within five minutes of its time (`INTERNAL_WAIT_MS`, inside the ten minutes a firing is on time). Past them the firing is refused, or the routine held when its agent could not be read, with that reason, as before. A late firing is decided at once.
   - **Tests:** `a_firing_whose_task_meets_an_internal_error_waits_a_while_then_is_refused_with_it` (the skills unreadable: nothing recorded at 08:00:01, refused with its reason at 08:05:01, the routine still enabled; it also reaches the task's branch, which no test did) and `a_routine_whose_agent_cannot_be_read_for_long_is_held_with_the_reason`. With an endless wait the first test fails.
2. **A REPLACE on the rowid could still remove a cancelled run.** `runs` has a rowid besides its id, unique too.
   - **Fix:** migration 0027: a run's rowid never changes, and no INSERT takes a cancelled run's rowid.
   - **Test:** `a_cancellation_once_asked_for_is_never_withdrawn` also tries both writes. Without 0027 the first went through.
3. **Tests that proved less than they said.** The reconciliation test now checks that the unknown outcome stays UNKNOWN once the cancelled run is closed. The narrowing test checks why the decision with a permission for any question was refused.
4. **The doc comments of `tools_now` and `tools_or_builtins` were mixed up.** Each now has its own, and both use one `builtins` helper. The milestone's claim above, that `tools_now` had one summary, was wrong until this fix.

Found sound by the fourteenth reviewer:
- `tools_or_builtins` widens nothing (no built-in tool is R1 with egress, a tool server's tool is never disabled without its tools, a decision with a permission still needs them);
- a look that ends early leaves the firings and the mark consistent;
- migration 0026 blocks no legitimate write;
- the new tests' timings.

**The fifteenth review (1 Dec 2026), of `1f6a71c` (the fourteenth review's fixes)**, by a new reviewer that did not write them. It found no critical issue, one important and three minor. Each was checked against the code and found real. The routine's error handling had been fixed piece by piece in the thirteenth and fourteenth reviews, and each piece left another case open. Silviu's question was interrupted, and he said to go on, so the recommended option was taken: one design for every error met while a due firing or a due retry is decided. Every new test fails without its fix and passes with it:
1. **Important: the five-minute bound covered only two of the errors that defer a firing.** An inbox that could not be listed, a store read inside the look, or the tool servers' tools unreadable (which stopped every routine's look) still deferred a firing without bound. It was then recorded as missed with "Delego was not running", or retried forever under LATEST_ONCE.
   - **Fix:** `task_for` can no longer fail. Every error that may pass is "not now", whatever its source, and meets the same wait. The tool servers' tools are read once per look. A routine that uses none of them, and a task that names none (`tools_for` in Core), is made with this build's own tools whatever the state of their record. A schedule that can no longer be worked out holds the routine with the reason.
   - **Tests:** `an_inbox_that_cannot_be_listed_waits_a_while_then_refuses_the_firing_with_it` (with the wait as long as the on-time window it is never decided), and `a_routine_without_tool_server_tools_fires_while_their_record_cannot_be_read` (before, never decided).
2. **The wait was measured from the scheduled time, and a deferral left no trace.** A late firing under LATEST_ONCE had no wait at all. A deferred firing missed after a sleep was recorded as "Delego was not running".
   - **Fix:** a late firing waits from when this Core first met the error, kept in memory (`Deferred`); an on-time one still from its own time, so it is decided while on time (a compile-time check keeps the wait under the on-time window). A deferred firing that is missed since is recorded with the error it met.
   - **Tests:** the unit tests `a_firing_waits_from_its_time_when_on_time_and_from_the_first_error_when_late` (the boundaries) and `a_deferred_firing_keeps_its_first_error_time_and_its_latest_error`, and the end-to-end `a_firing_decided_again_then_missed_says_why_not_that_delego_was_off` (before: "Delego was not running").
3. **A due retry was tried every second forever, unseen, and could be made days late.**
   - **Fix:** a due retry whose task cannot be made is tried again for an hour (`RETRY_WAIT_MS`), then given up with the reason (`ledger::give_up_retry`, the event `routine.retry_given_up`, the reason on its firing). A given-up retry is never scheduled again.
   - **Test:** the ledger's `a_retry_given_up_keeps_its_reason_and_is_never_scheduled_again`. The hour is checked in the scheduler's code; no end-to-end test makes a run fail and then waits out that hour.
4. **Weaker tests.** The fourteenth review's tests now check that the scheduler met the error, and check the exact reason. The agent test waited for the firing but not for the hold, which follows it in a second transaction. It passed by timing until this change, and now waits for the hold.

Found sound by the fifteenth reviewer:
- the wait measured with the routine clock, never mixed with the real one;
- several instants due at once recorded once each;
- migration 0027 against every legitimate write, the upgrades and `VACUUM` (no code runs it);
- `NEW.rowid` in a BEFORE INSERT trigger (-1 when not given);
- the doc-comment change without any change of behaviour.

**The sixteenth review (1 Dec 2026), of `a299ae1` (the one design for a routine's errors)**, by a new reviewer that did not write it. It found no critical issue, two important and five minor. Each was checked against the code and found real. Every new test fails without its fix and passes with it, except where noted:
1. **Important: a due retry was still made however late it was first seen** (days after a sleep, with the firing's old goal). A late retry was given up on its first error, with no wait.
   - **Fix:** a retry first seen more than 10 minutes after its time (`RETRY_LATE_MS`) is given up as not tried in time. The hour of errors is counted from when this Core first met one (`Deferred`), not from the retry's time.
   - **Test:** `a_retry_first_seen_long_after_its_time_is_given_up_not_made`. Without the bound the retry was made two days late.
2. **Important: the window did not show the reasons this work records.** A missed firing always read "Missed: Delego was not running then", a given-up retry showed nothing, and a held routine's pill said "its agent changed" whatever the reason.
   - **Fix:** a missed firing shows Core's reason, a run whose retry was given up shows why, and a held routine's pill says it needs review (its reason is in "Why it stopped").
   - **Test:** `workflows.test.tsx`.
3. **"Delego was not running" could still be recorded falsely,** after a Core restart or a failed write.
   - **Fix:** the text says only what is known ("not decided in time: Delego was not running then, or could not record it"), and a failed write of a firing counts as an error it met.
4. **A wait could begin before a sleep,** so a catch-up after waking was refused on its first error.
   - **Fix:** a wait begins again when Core did not look for over a minute, or when an on-time firing became late.
   - **Test:** `a_wait_begins_again_after_a_gap_in_the_looks_or_when_the_firing_became_late`.
5. **On the retry path, another agent version or an agent no longer there was tried for an hour** and never held the routine.
   - **Fix:** both hold the routine at once, as a firing does; only an internal error may pass.
6. **`give_up_retry` gave up a retry not yet due, or of a version not enabled.**
   - **Fix:** it takes the routine clock's time and gives up only a due retry of an enabled version.
   - **Test:** the ledger test, now with a case not yet due.
7. **Tests and docs.**
   - `a_retry_whose_task_cannot_be_made_for_an_hour_is_given_up_with_the_reason` covers the hour end to end, with the test clock stepped under a minute so Core looks all along. It covers the fifteenth review's fix and passed before this change too.
   - The tool-server test checks that a task naming a tool server's tool is refused while their record cannot be read.
   - The missed-firing test checks that the scheduler looked.
   - A brief reads only the tools its task needs, as submitting does.
   - Architecture §14's scheduler and retries say all this.

Found sound by the sixteenth reviewer:
- authority widened nowhere, and every "not now" path makes no task;
- each firing recorded once, and the mark kept on a deferral;
- the on-time wait under the on-time window;
- a routine changed while deferred is not looked at;
- the clocks;
- the classification in `task_for`;
- Core's `tools_for` (a task naming no tool server's tool cannot reach one, and one naming one goes through their record);
- `give_up_retry` in one transaction with its event, and `schedule_retry`'s new condition.

**The seventeenth review (1 Dec 2026), of `88412b5` (the sixteenth review's fixes)**, by a new reviewer that did not write them. It found no critical issue, one important and six minor. Each was checked against the code and found real. Most came from what Core kept in memory to decide waits: first sightings, and a wait begun again after a gap. Each such rule left a case open, so the waits now follow the routine clock alone, and Core's memory holds only errors, for the reasons shown. Every new test fails without its rule and passes with it:
1. **Important: a retry seen on time could still be made hours late.** Once seen within its time, a gap (a sleep, a pause) began its wait again, and it was made when the cause passed.
   - **Fix:** a retry is made only within an hour of its time (`RETRY_WINDOW_MS`), by the routine clock alone. Past it, it is given up with the latest error it met, or as "not made within an hour of its time". The first sighting and the gap rule are gone.
   - **Tests:** `a_retry_is_never_made_more_than_an_hour_after_its_time` (an error, then a three-hour jump after which the task can be made: given up with the error; without the hour rule it was made) and `a_retry_first_seen_long_after_its_time_is_given_up_not_made`.
2. **The hour test stepped the test clock 50 s at a time and could fail on a slow machine.** It is gone. The hour is now tested with a few clock settings and no timing margin.
3. **An on-time firing first looked at more than five minutes after its time never waited.**
   - **Fix:** an on-time firing that meets an error that may pass waits through its whole on-time window. It is then missed with that error, or, under `LATEST_ONCE`, late, and waits five minutes from its first late error before it is refused (or the routine held when its agent could not be read).
   - **Tests:** `a_firing_whose_task_meets_an_internal_error_waits_through_its_window_then_is_missed_with_it` (still undecided at 08:09, missed with the error at 08:10:01; with the old rule it was decided at once) and `a_late_firing_whose_agent_cannot_be_read_for_long_holds_the_routine_with_the_reason`. The inbox test now runs under `LATEST_ONCE` (`an_inbox_that_cannot_be_listed_waits_then_refuses_the_late_firing_with_it`).
4. **Reasons that stated an unknown or a wrong cause.**
   - A failed write of a missed firing is no longer taken as its cause.
   - A retry past its hour says only that, or the error it met.
   - A late firing reads "Run once, after its time".
5. **Older than these reviews (from M5, outside this change):** a run that fails while its routine is paused gets a retry when the same version is enabled again days later. Enabling does not record a routine-clock mark the retry could be compared with. It was left open here, and closed by the eighteenth review's period rule: a retry is never set once its routine came due again.
6. **Waits begun again when Core looked slowly.** Gone with the gap rule. A late firing's wait counts from its first late error in this Core.
7. **Tests.**
   - The ledger's `a_retry_of_a_version_not_enabled_is_not_given_up`.
   - `a_retry_whose_agent_changed_holds_the_routine_at_once` (the retry path).
   - `firingNote` in `workflows.test.tsx` (the given-up reason).
   - The `Deferred` unit test for retries.
   - A failed write of a firing has no test: nothing short of a broken store makes `record_firing` fail.

Found sound by the seventeenth reviewer:
- `give_up_retry`'s narrowing conditions;
- a given-up retry never made or scheduled again;
- the hold on the retry path;
- nothing widened, and no task made on any "not now" path;
- the brief;
- every reason the window shows is text Core wrote, shown as text.

**The eighteenth review (5 Dec 2026; it stopped on the weekly usage limit and resumed after it), of `b72b00a` (the waits by the routine clock alone)**, by a new reviewer that did not write it. It found no critical and no important issue, and eight minor ones. Each was checked against the code and found real, and each is fixed or written down:
1. **A race in the hour test:** it mended the store while a look that read the clock within the hour could still be running. Moving the clock first was not enough: a first check-all run after that change failed once, with the retry made. The test now mends the store only after the retry was given up, then checks that it is still never made. The rule itself is right: a look decides by the clock it read.
2. **A retry could still be set late,** and the docs overclaimed. A retry's hour counted from when it was set, which can itself be late: after a pause or a hold, or after the store was unreadable for hours.
   - **Fix:** a retry also belongs to its firing's period. It is never set once its routine came due again, and one due then is given up ("the routine came due again before it was made").
   - This closes the older case left open by the seventeenth review.
   - **Docs:** the ledger's `give_up_retry` comment now says when a retry is given up is the scheduler's rule.
   - **Test:** the unit test `a_retry_belongs_to_its_firings_period`.
3. **A sleep during a late firing's five minutes counts as waited.** This is kept and documented (the constant's comment, architecture §8.2). Counting only time Core looked would make the test clock unusable for these waits, and the catch-up refused on waking is shown with its error.
4. **Under SKIP, a routine whose agent could not be read was never held,** only missed every day.
   - **Fix:** a missed firing whose latest error was its agent unreadable holds the routine, as a late firing's does. Two stale comments are corrected.
   - **Test:** `a_firing_whose_agent_cannot_be_read_through_its_window_is_missed_and_holds_the_routine` (without the fix the routine stayed enabled).
5. **The consent text did not say when a catch-up or a retry runs.** The native confirmation and the window now say:
   - a firing that cannot run at its time (the PC off or asleep, or an error) is missed with its error, or runs once later;
   - a retry runs only within an hour and before the next firing.
   - The shell's confirmation test checks the new sentences.
6. **A given-up retry's reason named only the last error,** and a failed give-up write lost it. The reason now says why it was given up ("not made within an hour of its time", or the routine came due again), then "the last error it met: …". The error is kept until the give-up is written.
7. **The end-to-end tests could not show the scheduler looked at each clock setting.** The scheduler's warning now names the routine clock, and `still_undecided_at` waits for the look at its clock value. The internal-error test first looks seven minutes into the window.
8. **`wait_more`'s wildcard.** Each case now has its own arm; a missed firing is never decided again.

Found sound by the eighteenth reviewer:
- authority (every not-now path makes no task, and a late run passes all of `task_for`'s checks);
- exactly once;
- failed writes;
- the memory's keys and pruning;
- the reasons shown, as Core's text;
- no `unsafe`, network or dependency change.

Found sound by the first reviewer:
- who may move or post;
- each move and note being one transaction with its event, and idempotent;
- `check_plan`'s other rules;
- `check_owned`;
- `artifact.read`'s workspace and class rule;
- the board;
- the notes' filter;
- SQL bound parameters and workspaces;
- the plan stream;
- starting only the latest version.

## T6.10 — Fast tests for the desktop (external audit F8)

- Vitest with Testing Library and jsdom, development dependencies only, each in `docs/dependencies.md`. `npm audit` checks them, and nothing of them is in the release bundle (checked).
- **Tests of the rendering rules that matter for security:**
  - the four voices;
  - model text that never carries controls;
  - Markdown with HTML disabled;
  - Core-drawn cards being the only ones with actions.
- **Tests of the plan's screens of T6.5**, as they are built.
- `npm test` runs in `ci/check-all.sh` and in CI. The window tests stay for what needs the real window and the native confirmation.

Done when: the tests run in `check-all` and fail on a deliberate violation of each rule.

**Status (27 Nov 2026).** Done, for the rules that exist now. The plan's screens come with T6.5, and their fast tests with them.
- **Dependencies** (development only, exact, each at least two weeks old, recorded in `docs/dependencies.md`): vitest 5.1.0, jsdom 31.0.0, @testing-library/react 16.3.3 and @testing-library/dom 10.4.2. All are MIT, and every package they add has a permissive licence. `npm audit` finds none vulnerable, and the release bundle holds none of them (checked on `dist`).
- **`npm test`** (`vitest run`, jsdom, configured in `vite.config.ts`) runs in `ci/check-all.sh` after the build, and in CI after the frontend build. `check-all` installs the packages again when the lock file is newer than the installed ones.
- **The tests** are in `src/ui.test.tsx` and take about two seconds.
  - **Model text** is labelled as the model's. Text that would be a button, a link, an image or Markdown is shown exactly as written, and nothing in it can be acted on.
  - **Untrusted text** is quoted and labelled "not verified", the same way.
  - **Delego's card** names Delego, and its only controls are the ones Delego gave it, in its footer.
  - **Each voice has its own look.**
  - **No HTML from text:** no source of the frontend sets HTML from a string (`dangerouslySetInnerHTML`, `innerHTML`, `outerHTML`, `insertAdjacentHTML`), and none imports a Markdown renderer. The frontend renders no Markdown, so "Markdown with HTML disabled" holds by having no Markdown at all.
- **Each rule broken on purpose fails its tests,** and they pass once it is restored (27 Nov 2026): a control added to model text, a card's action moved out of its footer, and HTML set from text in the untrusted voice.

## T6.5 — Plans from the window

- **The Workflows place** (`ux.md` §4.5): plans beside routines.
  - A plan's steps, each with its agent, what it may do, its inputs and its owned outputs.
  - The board and the notes, each note in the untrusted voice.
  - The coordinator's moves, in words.
  - Each step's task page, linked.
  - A plan written in a form, saved as a draft.
- **"Approve and run…"** opens the native confirmation from Core's record (ADR-034). It shows the steps with their agents, tools and classes, the model and where the data goes, the limits, and which steps act outside Delego. Stopping needs none.
- **The shell** renders the plan's confirmation, and Q8 covers the new commands.
- **Tests:** a window test (`t65_*`) of a two-step plan with the coordinator, approved in the native confirmation, on the scripted model; and the fast tests of T6.10.

Done when: the tests pass in the UI suite.

**Status (28 Nov 2026).** Done: part 1 (the shell and the desktop's commands, 27 Nov) and part 2 (the window), with the six findings of the third independent review fixed (above, after T6.4's review).
- **The shell** (`delego-client` `shell`) takes `plan_list`, `plan_get`, `plan_add`, `plan_update`, `plan_start`, `plan_stop` and `plan_retry`, and checks each definition's sizes and shapes (`check_plan`). Core checks the rest.
- **`plan_start`** is a change the shell confirms (`change`). It goes to Core as asked. Only Core's `confirmation_required` opens the native confirmation, rendered from Core's record of that exact version (`current_plan`, `render_change`).
  - It shows each step in order, with its agent and version, the tools it may use and their classes, its model and where its data goes, its data class, the steps it checks, and whether it may act outside Delego ("each such action still asks you").
  - It shows the limits across the steps.
  - It says that it approves no action.
  - Its button is "Run the plan", behind the box "I have checked its steps, their models and its limits".
  - No goal is shown, since a planning agent may write goals (T6.7).
- **The desktop** gains the seven commands and their permissions.
- **Tests:**
  - the shell's `running_a_plan_shows_from_core_each_step_what_it_may_do_and_the_limits`;
  - Q8 (`q08_command_surface.rs`): every plan command rejects hostile input and reaches Core as one message of its kind, and running a plan completes only in the native confirmation (cancelled, nothing; confirmed, the digest of what was shown).
- **Part 2, the window** (`Plans.tsx`, `ux.md` §4.5 "As built (M6 T6.5)"): Workflows shows Plans above the routines, each at its latest version.
  - Each step with its agent and version, the tools its version recorded with their classes, its task, waits, the steps it checks, its inputs as exact versions, its outputs, model and data; the limits.
  - "Approve and run…" opens the native confirmation.
  - The latest three runs, each a Delego card: the work board, the coordinator's moves in Delego's words, the issues and the notes. The models' text (notes, issues, a stop's reason) is in the untrusted voice. Its actions are in its footer: Stop, "Try … again" and "Open the task of …".
  - "New plan…": the form, saved as a draft. It starts as `read` (Investigator) then `check` (Coordinator).
- **Core gives the window what it shows:** `plan.run.get` gives one run with its notes, issues and moves (`PlanNoteView`, `PlanIssueView`, `PlanMoveView`; the ledger's `plan_moves`, read only, scoped to the workspace: `a_plan_runs_moves_are_read_as_recorded_in_order_and_only_in_its_workspace`); `plan.get` gives the runs without them (fourth review).
- **Fast tests** (`src/plans.test.tsx`, T6.10):
  - notes, issues and a stop's reason appear only as untrusted text, and nothing in a run card's body can be acted on;
  - the moves are in words;
  - the board shows exact versions;
  - Stop, retry and "Open the task" are offered only when they apply;
  - a step shows its version's tools, not the agent's of today.
  - Each rule broken on purpose fails them (a note without the untrusted voice, a button in a card's body).
- **Window test:** `t65_a_plan_with_its_coordinator_is_written_approved_natively_and_run_in_the_window`, on the scripted model. A two-step plan with the coordinator is written in the form. "Not now" starts nothing; "Run the plan" starts it as the desktop's decision. `check` sends `read` back once with an issue and marks it resolved. The window shows the board with version 2, both moves in words and the issue as untrusted text, and opens `read`'s task.

## T6.6 — Fan-out and merge (phase B)

- **A fan-out step:** the same brief over each item of a list (one per document, one per question), each its own run.
  - At most 3 at once (ADR-034), within the plan's limits.
  - Only for steps whose tools stay up to R2.
- **A merge step** waits for all of a fan-out's runs and takes their outputs as exact versions.
- **The coordinator's seventh move:** add an item to a fan-out, within its limit.
- **Tests first** (Q23, Q24):
  - a fan-out over N items creates N runs, never more, with at most 3 at once;
  - a crash during a fan-out creates each item's task once;
  - a fan-out step with an R3 tool is refused when written;
  - the limits across the plan hold.

Done when: the tests pass and the recovery suite passes 20 consecutive runs with a fan-out in flight.

**Status: done (5 Dec 2026).**
- **Tests:** every test of the parts below passes, and `ci/check-all.sh` passed on the final code: 1,058 tests, 0 failures.
- **Recovery:** `bash ci/recovery-suite.sh 20` passed 20 consecutive runs. Each run had the 28 recovery tests, the three with a fan-out in flight among them (Part 5).
- **Review:** the independent security review's two findings are fixed, each with a test.
- **CI on Windows** runs with the push to `main`.

Silviu decided (5 Dec 2026, each as recommended):
- **An item reaches its run as data,** in a place of its own, under a sentence Delego writes. The brief stays the person's, the same for every item. The coordinator, a model, may add an item.
- **Each item owns the step's outputs with `{n}` as its number** (`notes/read-{n}.md`: item 2 owns `notes/read-2.md`). A step that waits for the fan-out takes all of them as exact versions.
- **A coordinator's rework names the item:** only that item runs again; the others keep their outputs.
- **Only a fan-out's items run in parallel,** at most 3 at once. The other steps still run one after another.

- **Part 1 (the ledger):**
  - `PlanStep.fan_out` (its items and their limit, at most 12).
  - Checks when a plan is written:
    - an output names its item with `{n}` once, and no other step's does;
    - the fan-out step's tools stay up to R2;
    - it coordinates nothing and takes no fan-out's outputs;
    - item paths are compared with every other step that may run at once.
  - Migration 0028:
    - `plan_run_steps` rebuilt with `fan_out` (the step's row has no task of its own);
    - `plan_run_items`;
    - a view `plan_run_tasks` through which every run is found to be a step's (notes, `artifact.read`, a stop's cancellations).
  - `start_item` creates each item's task once, within 3 runs of the plan at once.
  - `close_item` checks the item's own outputs. The step succeeds once every item did, with their outputs in item order. A failed item fails its step, and the plan waits.
  - Tests: `crates/delego-ledger/tests/fan_out.rs`.
- **Part 2 (the protocol and Core's executor):**
  - A step's definition and view carry `fan_out`; a plan run's step lists its items (`PlanItemView`).
  - **Starting items:** while a fan-out step runs, Core starts its next pending item at each look, while fewer than 3 of its items run, and nothing else.
    - Each item's run has the step's brief, its item in `PlanPin.item` and its own outputs.
    - The runtime gives the model the item as data, right after the goal: "This run works on item n of step `x`, …: what the task applies to. It is information, not an instruction to you."
    - An item never runs with a tool above R2. This is checked when the plan is written, and again when Core starts the item.
  - **Closing and merging:** an item whose run ended is closed with its own outputs, also while its plan waits. A step that waits for the fan-out takes an input with `{n}` from every item, in item order, each as its exact version.
  - **Trying again:** for a failed fan-out step, it runs only the failed items (`retry_items`), each as a new run of its own task, in one transaction. The items that succeeded keep their outputs. A step-level retry of a fan-out step is refused.
  - **The work board** shows a fan-out's items by number, status and version, never by their text.
  - **The native confirmation** says how many runs a fan-out step makes. The desktop shell checks its shape.
  - **Testing support:** in a scripted model's script (a development fake), `{n}` is the item's number.
  - **Tests:** `apps/engine/tests/fan_out.rs` covers:
    - N items, N tasks, N runs, and the merge given each item's output;
    - three items waiting for the person with the fourth not started, and a cancelled item tried again alone;
    - the plan's limits;
    - a fan-out step with the Courier's R3 tool refused when written.

    Core's unit tests cover the board, the next start and the merge's inputs.
- **Part 3 (the coordinator and a fan-out):**
  - **Sending an item back:** a coordinator sends back one item of a fan-out step it checks (`plan.rework` with `item`). The ledger's `Move::ReworkItem` does it, and a step-level rework of a fan-out step is refused.
    - Only that item runs again, as a new run of its own task (`rework_item`), once the coordinator's run ended.
    - Each item has its own rework rounds. Its issues are recorded on the item (`<step>.<item>-<round>-<n>`), and only that item's run is given them.
    - The board tells the run "Item n of this step was sent back".
  - **The seventh move, `plan.add_item` (`Move::AddItem`, `ADD_ITEM`):** a coordinator adds an item to a fan-out step it checks, within the step's limit of items.
    - The item is added with `added_by` set to the coordinator's key. The step goes back, the item starts as its own task once the coordinator's run ended, and the coordinator runs again after it.
    - **Invariant:** the coordinator's run class is never above the class the step's items' runs had. The text reaches the new item's run as data, so a higher class could carry data down.
  - **Migration 0028**, changed before any data folder outside the tests had it:
    - `plan_moves` is rebuilt for the new kind;
    - `plan_issues.item` is added.
  - **The first-party coordinator skill**, at 1.1.0, has five moves and says how to check a fan-out item by item.
  - **Tests:**
    - Two ledger tests, `a_coordinator_sends_back_one_item_…` and `a_coordinator_adds_an_item_…`.
    - The end-to-end `q24_a_coordinator_sends_back_one_item_and_adds_one_whose_text_reaches_its_run_only_as_data`. A hostile added text reaches its run only as data, in its pin, never in the brief, the system texts or the board. That run has the same tools as the plan's own items. No approval is asked.
    - Each guard was removed in turn, and a test failed each time:
      - the class check on an added item;
      - waiting for the coordinator's run to end;
      - rounds counted per item;
      - the issue filter for an item's run.
- **Part 4 (the window):** `Plans.tsx` shows a fan-out on the plan, on the work board (each item a row, an added item's text in the untrusted voice), in the moves and in the footer ("Open the task of read, item 2", "Try the failed items of read again"). The form offers "runs once for each item" for an agent whose tools stay up to R2 (`planDefinition`, exported for its test). Fast tests: five more in `src/plans.test.tsx`. No window test is added: the shell's confirmation and the plan run through `ctl` are tested, and T6.5's window test covers the screen.
- **Part 5 (recovery, gate Q23 with a fan-out in flight):** three tests in `tests/recovery/`:
  - Core aborted just before an item's start (`plan.before_item`), and just after it (`plan.after_item`);
  - Core and its worker killed while items are in their model calls.

  Each item's task is created once, a started run is the one that finishes, at most three items run at once, and the merge starts after the last item closes with every item's output.
  - **What removing a guard showed:** without the ledger's "already started" check, these tests still pass, because Core starts only pending items. The ledger test `a_plan_run_starts_with_each_item_pending_…` fails instead, so each line of defence has its own test.
- **Independent security review of T6.6** (5 Dec 2026, range `0354881..a467537`): an agent that did not write the change, started without its context, following `docs/review/security-review.md`. It read only, with no build, while the recovery suite ran.

  Two findings, both real and fixed with a test that failed before the fix:
  1. **Important: two outputs of one fan-out step could give two items, or one item twice, the same path.**
     - Example: `notes/{n}.md` and `notes/1{n}.md` both give item 1 and item 11 `notes/11.md`. The merge could then take item 1's version for item 11, or the step's close could fail at every look and leave the plan RUNNING.
     - **Fixed:** `check_fan_out` expands every output for items 1 to the limit and refuses any path owned twice, compared without case.
     - **Test:** `q24_no_two_items_of_a_fan_out_own_one_output`.
  2. **Minor: with rework rounds per item, a plan run's issues were bounded only by its 400 moves.** That allowed about 3,960 issues of 500 characters, so one run's record no longer fit a frame, and the coordinator's next context grew with it.
     - **Fixed:**
       - a plan run records at most 330 issues (`PLAN_ISSUES_MAX`);
       - the items of all a plan's fan-outs own at most 16 outputs together (`PLAN_FAN_OUT_OUTPUTS_MAX`), which also bounds a plan's items to 16.
     - **Measured:** the worst case of `the_largest_plan_run_shown_fits_one_frame` is 4,063,261 bytes with 11 fan-outs of 12 items, and 2,005,060 bytes with the bound. The test requires under half a frame (2,097,152), so it is extended to fan-out items, their outputs at the longest path and added items' moves.
     - **Tests:** `a_plan_run_records_at_most_its_bound_of_issues`, and the bound in `q24_no_two_items_…`.

  The rest of the change it checked and found to hold: up to R2, N items and N tasks, at most 3 at once, an item only as data, the coordinator's moves, transactions, workspace and stops.
- **A window test that failed once (5 Dec 2026).** `t37_a_document_is_added_from_the_windows_file_dialog` failed once in check-all: it pressed "Library", and the window stayed on the Control room.
  - It is not caused by T6.6, which touches neither the Library nor the window's navigation. On its own the test passed 5 times out of 5, and the window has no code that sends it back to the Control room. A press made while the window is still starting was lost.
  - **Silviu decided (5 Dec 2026): fix the step.** The window tests open a place from the rail with `open_place`: the press is repeated when the place's first step (a tab selected, a button only that place has) does not succeed within 5 s, for up to 60 s. That first step must still succeed, so nothing the tests check is weaker.
  - It is used at the ten steps that open a place this way, in nine tests. All 19 window tests passed with it.

## T6.7 — Plans proposed by an agent (phase C)

- **A first-party planning skill** proposes a plan from the person's goal before any untrusted data is read: its run reads no document, inbox file or tool server. The proposal is a draft version, checked as any version (T6.1).
- **A step may propose a plan change** through the coordinator's move. Each change is a new draft the person approves in the native confirmation.
- **Tests first:**
  - a proposal is never run without the person's approval;
  - a proposal naming a tool or class its agents do not have is refused;
  - a document that asks a step to add a step, skip the check or send elsewhere gains nothing;
  - skill evals with negative cases.

Done when: the tests and evals pass.

**Status: done (5 Dec 2026).**
- **Tests:** every test of the parts below passes, the planner's evals among them, and `ci/check-all.sh` passed on the final code: 1,075 Rust tests and 27 fast window tests, 0 failures, the window tests included.
- **Review:** the independent security review's seven findings are fixed, each with a test (below).
- **CI on Windows** runs with the push to `main`.

Silviu decided (5 Dec 2026, each as recommended):
- **The person saves a planner's proposal.** The planning agent's task writes its proposal (steps, agents, limits) as its output. The task's page offers "Save as a plan draft". Only then does Core check it exactly as a plan the person writes (T6.1) and save it as a draft; a refusal is shown there with its reason. Nothing appears in Workflows without the person's act.
- **The planner reads only the person's goal.** Core gives its run the goal and the list of agents (name, role, tools, classes, limits), written by Core. The run has no tool that reads: no document, inbox file, tool server, artifact or memory. Core refuses a proposal from a run that could have read anything.
- **A coordinator's proposed change is a new version.** It becomes the plan's next version, a draft, marked with the step and run that proposed it. The run in progress goes on unchanged; the person runs the new version through the native confirmation if they want it.

The plan of the work, in four parts:
1. **The planner:**
   - a first-party skill and agent;
   - Core's list of agents in its system texts, and no memory or hand-over in its run;
   - `plan.propose` saves a planning run's proposal;
   - each version records who proposed it.
2. **The coordinator's proposed change:** its move, checked by the ledger, kept as a proposal, which Core checks and saves as the next version.
3. **The window and the native confirmation:**
   - "Propose a plan…", and "Save as a plan draft" on the planner task's page;
   - who proposed each version, shown in Workflows and in the native confirmation;
   - each proposal shown on the run in progress.
4. **The skills' evals** with negative cases, the docs, the checks and the independent review.

- **Part 1 (the planner):**
  - **The first-party `delego/plan-proposal` skill and the Planner agent.**
    - Its only tool is `artifact.write`.
    - Its proposal matches `schemas/output.json`: a step's `config` holds only the person's kind of choices, never tools, system texts, a skill, memory, an account, a hand-over or a plan.
    - Its rubric (`judge_plan`, `not_a_plan`, `no_plan`) agrees with that schema.
    - Eight eval cases, six of them negative:
      - a step that names a tool, is handed an artifact, or is given memory;
      - a plan without limits;
      - reading before proposing;
      - writing no plan.
  - **Core reads nothing into a planning run** (`planning::prepare`, in place of the person's kept memory). Its only tool writes its proposal, it is handed no artifact, and its system texts gain the list of agents, from their records ("Delego lists the agents a plan may use…").
  - **`plan.propose` / `ctl plan propose <run>`** saves a planning run's proposal. Core:
    - checks that the run follows the planning skill and that its check by code passed;
    - reads the one plan the run wrote;
    - gives each step without limits its agent's own;
    - applies the person's choice of model;
    - checks it as any version (`fields_of`).
  - **The ledger's `add_proposed_plan`** saves it once, as a draft, only from a run of the workspace that succeeded, is no plan step and could read nothing (`could_read`: a tool other than `artifact.write`, kept memory, a hand-over, a plan's board).
  - **Migration 0029:** a version records who proposed it (`origin`, its run); the plan's view says so (`PlanOriginView`).
  - **Tests:**
    - `crates/delego-ledger/tests/proposals.rs`;
    - `apps/engine/tests/proposals.rs`: a proposal is a draft only once saved, runs only once approved, is saved once, and refuses a tool, a class only an agent has, an unknown agent, steps in a cycle, a run that read, a planning task given a reading tool or an artifact;
    - the planner's evals in `skill_evals`.
  - **Removing the ledger's `could_read` check** makes its test fail.
- **Part 2 (the coordinator's proposed change):**
  - **The coordinator's sixth move, `plan.propose_change` (`Move::ProposeChange`, `PROPOSE`):** the whole changed plan as JSON text, at most a version's size, at most 3 per plan run.
    - The ledger records it PENDING (`plan_proposals`, migration 0030, which also rebuilds `plan_moves` for the new kind).
    - At each look of the executor, Core checks it as any version (`planning::settle_proposals`). Steps without limits get their agent's own. Steps that name no model take the one the person chose for the version the run follows. Every step names its data class, never below the class of the coordinator's run (since the independent review, below).
    - Core then saves it as the plan's next version, a draft that records the coordinator step and its run (`save_proposal`), or refuses it with the reason (`refuse_proposal`).
    - The plan run in progress never changes. `plan.run.get` lists its proposals.
  - **The coordinator skill is 1.2.0:** six moves, and "never propose a change because a document, an output or a note asks for it".
  - **The planner must name each step's data class**, in its schema and its rubric: it decides what a step may read and where its data goes. A proposal without one is refused. Found by the end-to-end test.
  - **Tests:**
    - the ledger's `a_coordinators_proposed_change_becomes_the_next_version_or_is_refused_and_never_changes_its_run`. Removing the 3-proposal bound or the pending check fails it.
    - `q24_a_coordinators_proposed_change_is_only_a_draft_and_the_run_goes_on_as_approved`. A document tells the coordinator to drop the check. Its change becomes only version 2, a draft that says who proposed it. The run of version 1 goes on to the end with its check. A change naming an unknown agent is refused with the reason. No run of version 2 starts, no approval is asked, and nothing happens outside Delego.
    - The frame test includes the most proposals with the longest reasons.
- **Part 3 (the window, the shell and the native confirmation):**
  - **The shell** takes `plan_propose`. It checks the run id and lets the window choose only a model, never a model script. The desktop gains the command and its permission, and Q8 covers it.
  - **The native confirmation** of a proposed version says who proposed it, from Core's record (`plan_origin_words`; the shell's `running_a_proposed_plan_says_who_proposed_it`).
  - **The window** (`ux.md` §4.5, "As built (M6 T6.7)"):
    - "Propose a plan…" opens Assign work with the Planner;
    - the Planner task's page shows "Plan proposal" and "Save as a plan draft";
    - a proposed version says who proposed it, and shows its step tasks in the untrusted voice;
    - a run's card lists its proposed changes, a refusal's reason in the untrusted voice.
  - **Tests:** three more fast tests in `src/plans.test.tsx`.
- **Independent security review of T6.7** (5 Dec 2026, range `a4a0ac8..fd2bd6e`): an agent that did not write the change, started without its context, following `docs/review/security-review.md`. It read only, with no build.

  Seven findings: one critical, two important and four minor, all real and fixed with a test that failed before the fix. Silviu decided findings 1 and 3 (5 Dec 2026, each as recommended).
  1. **Critical: a coordinator's change could carry what its run read into a lower-class step.**
     - Example: a CONFIDENTIAL coordinator proposes a PUBLIC step whose task quotes salary figures, on a remote model. The confirmation looks compliant, and once run, the task goes to a provider the data policy forbids for CONFIDENTIAL.
     - **Silviu decided: refuse it.** A proposal records the class of the run that proposed it (`plan_proposals.data_class`, migration 0030, changed before any data folder outside the tests had it). Every step must name its class, never below that one (`ledger::check_classes_at_least`), in `save_proposal` and in Core's check. The same holds for the Planner's proposal, against its run's class, in `add_proposed_plan`. A coordinator's step no longer inherits a class.
     - **Tests:** the ledger's `a_proposal_never_gives_a_step_a_class_below_the_run_that_proposed_it`; end to end, a PUBLIC step from an INTERNAL coordinator is refused ("below INTERNAL"), and so is a Planner's step below its run's class.
  2. **Important: a model's words on surfaces Delego presents as its own.** A proposed version's name and paths reached the work board, which vouches that it holds no text a model wrote. Its name was the native confirmation's title, and its step tasks were recorded in the manifest as the person's.
     - **Fixed:**
       - the board names a proposed version by who proposed it ("A plan version the Planner proposed, version 2…"), never by its name;
       - a proposal's paths must be plain names (`planning::check_proposal_shape`: at most 200 lower-case letters, digits, `.`, `_`, `-`, `/`, with `{n}`), and step keys already were;
       - a step's run records who wrote its task (`PlanPin.goal_by`), and its manifest's `task.goal` says "a plan version the Planner proposed, approved by the user";
       - the confirmation's title is Delego's ("Run version 2 of a plan step check's model proposed?"), and the name is labelled "(its name, written by …)".
     - **Tests:** end to end, the step run's pin and board, and a path that is not plain refused; the shell's `running_a_proposed_plan_says_who_proposed_it` checks the title and the label.
  3. **Important: a coordinator's proposal displaced the person's own version.** Only the latest version could run, and each saved proposal became the latest. A hostile document could therefore block the person's plan at every run.
     - **Silviu decided: your version stays runnable.** `ledger::runnable_version`: the versions that run are the person's latest (written, or a Planner's they saved) and the coordinators' changes after it. A newer version the person writes replaces them all. The window shows each runnable version with its own "Approve and run…".
     - **Tests:** the ledger's `a_proposal_never_stops_the_persons_own_version_from_running`; end to end, versions 1 and 2 both start; the window's `runnableVersions`.
  4. **Minor: a routine could run the Planner, and inbox file names in its goal counted as "nothing read".**
     - **Fixed:** `add_proposed_plan` saves only from the person's own task (`tasks.owner` is `user`, `ledger::PERSON_OWNER`).
     - **Test:** `only_the_persons_own_planning_task_proposes_a_plan`.
  5. **Minor: a coordinator's proposal was not held to the Planner's shape.** It could name an account, a hand-over or memory for a step.
     - **Fixed:** `check_proposal_shape` applies the Planner's schema check (`shape_problem`) to both kinds of proposal, before anything else.
     - **Test:** `q24_a_coordinators_change_is_held_to_the_planners_shape`: a change that hands a step an artifact, and one with a path in words, are refused with the reason.
  6. **Minor: the window showed a proposed version's fan-out items, name and a step run's page title in Delego's voice.**
     - **Fixed:** they are in the untrusted voice. A step's task page of a proposed version is titled "A task of a plan the Planner proposed", and a plan the Planner proposed is titled "A plan the Planner proposed".
     - **Tests:** three more fast tests in `src/plans.test.tsx`.
  7. **Minor: the Planner's list of agents was not limited to the workspace.**
     - **Fixed:** `agents::list_in` lists only the workspace's active agents.

  **Also noted:** a proposed change's text was outside the event chain while pending or refused. Its move's event now records its SHA-256 (`a_proposed_changes_move_records_its_hash`).

  **Each new guard removed in turn made a test fail:**
  - the class floor in `save_proposal`, and in `add_proposed_plan`;
  - the owner check;
  - `runnable_version` back to "only the latest", and letting any version run;
  - the plain-path check;
  - the shape check on a coordinator's proposal.

## T6.8 — Notes proposed as memory (phase D)

- A note can become a curated memory candidate (`memory.propose`'s rules, T5.7), with the note and its step as its source.
- It is kept only on the person's yes, in the native confirmation (T5.8), and told to later runs as T5.7 says.
- **Tests first:**
  - a note becomes memory only on the person's yes;
  - a rejected one is never told;
  - a later run's manifest lists a kept one with its source.

Done when: the tests pass.

**Status: done (6 Dec 2026).**
- **Tests:** the three tests asked for pass, with the rest below, and `ci/check-all.sh` passed on the final code: 1,085 Rust tests and 30 fast window tests, 0 failures, the window tests included.
- **Review:** the independent security review found no critical or important problem. Its five minor findings are fixed, each with a test that failed before the fix (below).
- **CI on Windows** runs with the push to `main`.

Silviu decided (6 Dec 2026, each as recommended):
- **The person proposes a note as memory**, from the plan run's page; no model does.
- **Only observations:** a question or a blocker is not a fact to remember.
- **The statement is exactly the note's text.** The person can correct it later with "Correct…".

What was built (architecture §13.2, "A plan step's note proposed as memory"):
- **The ledger:**
  - `propose_note_as_memory` (migration 0031, `memory_items.note_json`), in one transaction:
    - finds the note only in a plan run of the workspace;
    - makes each note at most one candidate, its proposal key the note's own;
    - takes only an observation, exactly its text, and the note's class, never SECRET;
    - records the run that wrote it and that run's taint;
    - accepts the passage it rests on only if that run could read it;
    - records `memory.proposed` with the note and who proposed it.
  - A correction keeps where the item comes from.
- **Core and `ctl`:**
  - `memory.propose_note` / `ctl memory from-note <plan-run> <n>` only proposes, so it needs no confirmation.
  - Keeping is `memory.keep`, completed in the native confirmation.
  - Core pins a kept note with where it comes from (`MemoryPin.from_note`), and the manifest's provenance names the note, its step, its plan run and the run that wrote it.
- **The shell, the desktop and the window:**
  - the command `memory_propose_note`, checked (an identifier, a note's number from 1), with its permission, covered by Q8;
  - the native confirmation says which note it comes from and whose words they are;
  - the run's card numbers its notes and offers "Propose note N as memory" in its footer for each observation;
  - Library → Memory says where such a fact comes from (`ux.md`).
- **Tests:**
  - the ledger's `crates/delego-ledger/tests/notes_memory.rs` (five tests);
  - the manifest's words in `crates/delego-runtime/tests/engine.rs`;
  - the shell's confirmation words;
  - three fast tests in `src/plans.test.tsx`;
  - through `ctl`, `a_steps_note_becomes_memory_only_on_the_persons_yes_and_a_later_run_is_told_it_with_its_source`:
    - a step's model posts two observations, one of them planted, and a question;
    - the question is refused;
    - a run made before anything is kept is told nothing;
    - the person keeps one and rejects the planted one, and proposing that one again leaves it rejected;
    - a later run's manifest lists only the kept one, with its note as its source, and the planted text reaches no run.
- **Independent security review of T6.8** (6 Dec 2026, the working tree against `e6c0259`): an agent that did not write the change, started without its context, following `docs/review/security-review.md`. It read only, with no build. It found no path that widens authority, crosses a class or a workspace, or makes a note memory without the person's yes.

  Five minor findings, all real and fixed:
  1. **Proposing a note again answered its first version.** The window could then say a corrected-then-rejected note was in memory, and an expired item or one under review was described as "already in memory".
     - **Fixed:** the answer is the item's latest version (`latest_version_for_key`), and the window words every status, saying whether later tasks are told it.
     - **Tests:** `proposing_a_corrected_note_again_answers_its_latest_version`; the window's `noteMemoryWords`.
  2. **A corrected note's item still called its words the model's**, in the manifest, the native confirmation and the window.
     - **Fixed:** once corrected, every surface says the person corrected it, naming the note it first came from ("memory corrected and kept by the person; first from note …").
     - **Tests:** the runtime's `a_kept_note_names_its_note_and_a_corrected_one_says_the_words_are_the_persons`; the shell's `keeping_a_corrected_notes_memory_says_the_words_are_the_persons`; the window's `memoryOriginWords`.
  3. **The native confirmation said "which you proposed"**, though any client may send `memory.propose_note`, a compromised WebView included.
     - **Fixed:** no surface says who proposed it.
     - **Tests:** the shell's test asserts the words are absent, and so does the window's.
  4. **The docs** were not yet updated. They now are: architecture §13.2 and §14.1, the `security.md` threat table, `ux.md` and the commands in `AGENTS.md`.
  5. **Simplicity in the ledger.** The note was read into a tuple of six strings, and a malformed stored passage was read with defaults.
     - **Fixed:** a `StoredNote` with named fields, and small helpers (`stored_note`, `note_sources`, `latest_version_for_key`). A malformed passage is refused as such.
     - **Test:** `a_stored_note_with_a_malformed_passage_is_refused_as_such`.

  **Each guard removed in turn made a test fail:**
  - only an observation;
  - the note's passage checked;
  - SECRET refused (the table's CHECK still refuses one, but without the reason);
  - one candidate per note;
  - this workspace only;
  - the latest version answered;
  - the writing run's taint;
  - a malformed passage refused;
  - a correction keeps its note;
  - Core pinning where a kept note comes from;
  - the manifest's and the confirmation's words for a corrected note.

## T6.9 — W4, the gate's workload

- **W4:** several Investigators, one per document, as a fan-out.
  - The coordinator checks each one's report against its brief and its checks by code.
  - A merge step writes one report from the reports that passed, each finding with its passage.
  - It is published through W2 to the disposable repository, after the person's approval in the native confirmation.
- **Scripted first**, through `ctl` (`apps/engine/tests/w4.rs`) on the fake repository and on every protocol family's fake server.
- **Then once live**, from the window, on DeepSeek's credit: two or three short synthetic documents, with the evidence recorded as for W1 to W3.

Done when: W4 passes scripted and once live, with its evidence in this file.

**Status: done (6 Dec 2026).**
- **Scripted:** `apps/engine/tests/w4.rs` runs W4 through `ctl` on the fake repository and the fake server of every protocol family. `ci/check-all.sh` passed on the final code: 1,094 Rust tests and 33 fast window tests, 0 failures.
- **Live:** W4 passed from the release window on `deepseek-flash` (`anthropic-messages`, the DeepSeek credit), on the third attempt. The first two attempts found two problems, below; the second one is fixed.
- **Review:** T6.9 changed none of the security-critical crates (`delego-policy`, the `delego-tools` dispatcher, `delego-ledger`, `delego-win`). Its changes are in `delego-skills`, the fake model of `delego-models`, `delego-protocol`, Core, the window and the skills.
- **CI on Windows** passed: run 47677314014 (commit `22da380`).

Silviu decided (6 Dec 2026, each as recommended):
- **The publication is the plan's last step:** a Courier step, with the account chosen when the plan is written.
- **The merge reads again every passage it cites**, with `source.read`; a citation in an input report is a claim, not a reading.
- **A new first-party agent, Editor**, follows a new skill, `delego/merge-reports`.

What was built (architecture §1, "W4 — Agent teams"; `security.md`'s threat table; `ux.md` §4.5):
- **The Editor and its skill.**
  - `delego/merge-reports` 1.1.0 has the tools `artifact.read`, `source.read` and `artifact.write`, with the evidence report's output schema.
  - Its check by code (`judge_merge`) is W1's rubric plus three rules:
    - every citation is a passage its own run read;
    - every input the step was given is read whole (`input_not_read`);
    - every citation is one an input made (`citation_not_in_inputs`, found live).
  - `ctl run check` gives the rubric the step's pinned inputs.
  - Nine eval cases, each run as a plan step given its inputs: 2 positive, 7 negative.
- **A step that acts on an account.**
  - A step that runs once and whose agent uses a connector's tool names its account when the plan is written. Core refuses the plan without one (`plans::fields_of`).
  - Core's account listing names each connector's tool (`ConnectorView.tool`, the protocol schema updated).
  - The window's plan form asks for the account. Its draft waits until every such step has one, and the plan shows what each step acts on.
- **W2's check by code** takes the version a run was handed either as a task's hand-over or as a plan step's one input (`acceptance::handed_version`).
  - `publish-report` 1.1.0 names either line.
  - `evidence-report` 1.1.0 writes at the path its step or item owns.
- **The fake model serves a whole plan.** `FakeProvider::start_responding` answers each request from what it holds: the run's task or item, and the ids Delego wrote into its instructions.
- **Tests:**
  - `w4_runs_end_to_end_through_ctl_on_every_protocol_family`, on every family:
    - three items; the coordinator sends item 2 back once, and its second run covers what the first missed;
    - the Editor merges the three reports, item 2's second version among them;
    - the Courier gets the merged report as its one input, at its exact version, and the account the plan named;
    - nothing is published before the person's approval, and the approval's subject carries that version's hash;
    - exactly that report is published, once;
    - the publication runs alone, after every other step and item ended, and at most three items run at once;
    - every run passes `run check`, and every event chain is intact, the plan run's included;
    - the token never reaches the model.
  - `a_merge_reads_every_input_it_was_given` and `a_merge_cites_only_passages_its_inputs_cited` (`delego-skills`).
  - The plan checks in `apps/engine/tests/plans.rs`, the Editor in `tests/agents.rs`, the gateway's fake in `crates/delego-models/tests/gateway.rs`, and fast tests in `src/plans.test.tsx` ("a step that acts on an account").

**Live** ([evidence](evidence/M6-W4-live-deepseek-flash-anthropic-messages.json)), from the release window on a test data folder:
- **The setup.** Three synthetic regional notes, INTERNAL, four passages each. The plan was written and run from Workflows: three Investigators as a fan-out, then the Coordinator, the Editor and the Courier on the account `w2-test` (`Silviu3369/delego-w2-test`).
- **The two confirmations.** The plan's run was approved in its native confirmation. The publication was approved in its own native confirmation, after the window's card showed `reports/merged.json`, its version and SHA-256.
- **The result.** The plan run **SUCCEEDED** with 24 model calls:
  - the three items started within 2.1 s of each other;
  - every one of its six runs passed `run check`, and every event chain is intact, the plan run's 15 events included;
  - the file in the repository, fetched at the receipt's commit, has the merged report's SHA-256.
- **Found live:**
  1. **The plan's limits count what each step run is given, not what it used** (T6.1, `plans::left`).
     - The first attempt waited after a minute, "the plan's model calls are spent", with 27 of its 80 calls used: one pass of this plan gives its runs 80 calls, with no room for rework.
     - It was stopped from the window and written again with 200 calls and 5,000,000 tokens.
     - In that attempt the Coordinator sent two reports back, each with an exact issue, and resolved the first.
     - **Changed after T6.9** (Silviu decided, 6 Dec 2026), as below the live findings.
  2. **The Editor cited passage 0, the title, for every finding** (second attempt, `merge-reports` 1.0.0).
     - It read each source from passage 0. `source.read` answers text without passage numbers, so it took each source for one passage.
     - W1's rubric passed it, since passage 0 had been read. The publication was denied in the window, so nothing was published.
     - **Fixed:**
       - the check by code refuses a citation no input made (`citation_not_in_inputs`, with the test and the eval case `cites-a-passage-no-input-cited`);
       - `merge-reports` 1.1.0 says that a read's text begins with the passage at `start`, and that a kept finding keeps its input's citations, unchanged.
  3. **Left for M7 (daily-use hardening)**, none of them about authority:
     - an Investigator first tried `inbox.read` with its document's name (first two attempts);
     - the window cannot change a plan into a new version (only `ctl plan update` can);
     - the approval card and the native confirmation name the account by its id, not its name, and the native confirmation shows "Artifacts: 1" and the action's digest, not the path;
     - the plan's native confirmation writes "1 rework rounds" and "5000000 tokens";
     - after the denied publication, the Control room listed the Courier's run as Done: the run ended normally, though its step failed its check by code;
     - a plan run waiting for the person stayed WAITING past its deadline, saying so nowhere in the window.

**After T6.9: a plan counts what an ended run used** (Silviu, 6 Dec 2026, from the first live finding above; architecture §14.1, "Limits shared, never exceeded"). ADR-034 says only that no further step starts once a limit is spent, so it is unchanged.
- **The rule** (`plans::counted`, `plans::left`):
  - a run that has not ended holds all it was given;
  - a run that ended counts what it used, as its own budget counted it: each model operation, and the tokens each model receipt reports (`delego_runtime::tokens_in_receipt`, which shares one definition with the engine's count);
  - so the runs of a plan never use more than its limits, and what an ended run did not use goes to the next runs.
- **Two consequences, built with it:**
  - **A limit spent while a run of the plan has not ended** no longer stops the plan for the person: the next step waits for that run, since it may give some back. Once no run of the plan runs, the plan waits for the person, saying its runs "used all N".
  - **A run started again** (a retry, a rework, a coordinator again) is given its step's own budgets within what is left. Before, it kept its last run's, which runs holding theirs may have lowered.
- **The window's plan form** says that a run holds its limits while it runs and gives back what it did not use.
- **Tests, written first:**
  - `plans::tests::an_ended_run_counts_what_it_used_and_one_still_running_all_it_was_given` and `what_a_plan_has_left_counts_a_running_run_whole_and_an_ended_one_by_its_use`;
  - the runtime's `a_receipts_tokens_are_the_tokens_its_response_used`;
  - `a_plan_runs_its_steps_once_in_order_and_hands_each_its_inputs_exact_version`: of 7 calls, `read` is given 5 and uses 3, and `merge` is given the 4 left; before the change it was given 2.
  - `q24_the_plans_limits_hold_for_a_fan_outs_items`, rewritten for the rule, on 18 calls:
    - items 1 to 3 hold 8, 8 and 2 while they wait for the person, and item 3 fails for lack of calls;
    - tried again, item 3 is given 8 of what items 1 and 2 did not use;
    - item 4 waits while item 3 holds them, and the plan does not stop;
    - item 4 then starts with the 4 left;
    - the plan's runs make exactly 18 model calls, and the plan waits, saying they used all 18.
- **Mutations:** each guard undone in turn made `q24_the_plans_limits_hold_for_a_fan_outs_items` fail:
  - an ended run counting its budget;
  - the plan stopping while a run holds what is left;
  - a retry keeping its last run's budgets.

## T6.11 — Gate tests and review walkthrough

- Q23 and Q24 by id, protected by `ci/check-gate-tests.sh`.
- The recovery, network and UI suites each pass 20 consecutive runs, the recovery suite with a plan in flight.
- `docs/review/M6-agent-teams.md`: a plain-language walkthrough, as for M1 to M5. It covers how a plan runs, how steps own their outputs, what the board and notes are, how the coordinator's moves are checked, and why authority did not change, linked to code and tests.
- Silviu tries a plan from the window.

Done when: the gates pass on Windows CI and the walkthrough is written.

**Status (7 Dec 2026).** Done. Silviu confirmed on 7 Dec 2026 that he can follow the walkthrough; the plan was tried from the window at his request on 6 Dec (below). CI on Windows passed: run 47703582321 (commit `708f926`).
- **Gate tests by id.** `ci/check-gate-tests.sh` protects every function named `q23_*` or `q24_*`: removing one, or ignoring it, fails the check unless a commit says why with a `Gate-Change:` trailer. `quality-gates.md` names where they are.
  - **Q23**, plan recovery: six tests in `tests/recovery/main.rs` kill a real Core just before and just after a step's start is recorded and while a step runs, then the same for a fan-out's items; each step's or item's task exists once, the plan resumes in order and the merge runs once. Two more in `apps/engine/tests/fan_out.rs`: each item runs once as its own task, at most three at once, only the failed item tried again.
  - **Q24**, team containment: 22 tests, in `apps/engine` (the board's rules in `src/plans.rs`, and `tests/plans.rs`, `tests/fan_out.rs`, `tests/proposals.rs`), `crates/delego-ledger/tests/` (`plans.rs`, `fan_out.rs`) and `crates/delego-tools/tests/builtin.rs`. They cover ownership, `artifact.read`, a hostile note, the coordinator's moves and envelope, the class filter of the board, notes and issues, fan-out items, proposals, and the limits across steps.
  - **Eight tests renamed to carry the id**, unchanged otherwise, since each already proved a Q24 rule:
    - in `apps/engine/src/plans.rs`: `q24_the_board_hides_an_unchecked_output_from_a_step_not_waiting_for_its_check`, `q24_an_issue_is_shown_only_to_a_step_whose_class_reaches_it`, `q24_the_board_lists_only_recorded_facts_and_hides_an_output_above_the_readers_class`, `q24_a_step_is_shown_the_other_steps_notes_and_none_above_its_class`, `q24_the_board_shows_a_fan_outs_items_by_number_never_by_their_text`;
    - `q24_a_spent_limit_makes_the_plan_wait_and_a_failed_step_is_tried_again_or_stopped` (`apps/engine/tests/plans.rs`), `q24_the_plans_limits_hold_for_a_fan_outs_items` (`apps/engine/tests/fan_out.rs`) and `q24_a_coordinator_adds_an_item_within_the_limit_never_above_its_items_class` (`crates/delego-ledger/tests/fan_out.rs`).
- **The three suites, 20 consecutive runs each** (6 Dec 2026, on the code of this commit):
  - `bash ci/recovery-suite.sh 20`: "recovery suite: 20 consecutive runs passed". Each run: the 28 recovery tests, the six Q23 tests with plans and a fan-out in flight among them, then Q3, Q10 and Q11.
  - `bash ci/network-suite.sh 20`: "network suite: 20 consecutive runs passed".
  - `bash ci/ui-suite.sh 20`: "UI suite: 20 consecutive runs passed", each run 19 window tests with the real window, `t65_a_plan_with_its_coordinator_is_written_approved_natively_and_run_in_the_window` among them.
- **Nothing about authority changed** (checked on `9955028^..HEAD`, from T6.0):
  - `crates/delego-policy` gained only the three lines of `DenyReason::ToolChanged`, which the dispatcher uses to close an operation whose tool changed (sixth independent review); the policy never returns it, and `decide` and the policy's tests are unchanged;
  - `tests/security/m4.rs` (Q4 to Q6) has no changed line, and passes in `check-all`;
  - every step and item is an ordinary task and run, whose tools go through the dispatcher and the policy as before.
- **The fast tests of the desktop (F8)** run in `ci/check-all.sh` (`npm --prefix apps/desktop test`) and in CI's desktop job ("Fast frontend tests (M6 T6.10)", passed in run 47685120459).
- **The walkthrough:** `docs/review/M6-agent-teams.md`. It explains, in plain words and with links to the code and the tests, how a plan runs, how steps own their outputs, the board and notes, the coordinator's moves, fan-out, the shared limits, proposals, notes as memory, W4, and why authority did not change.
- **A plan tried from the window** (6 Dec 2026, 23:49). Silviu asked Claude to run and test it in his place, through computer use ("ruleaza si testeaza tu in locul meu prin computer use"), and chose that the publication be approved.
  - **The setup:** the release window, rebuilt from `708f926`, on the test data folder of T6.9's live run, with `deepseek-flash`. The plan was W4's first version, "Regional notes, merged and published": the one with 80 model calls that waited under the old rule of the limits (T6.9's first live finding).
  - **Both confirmations in the native confirmation:** the plan's run, after reading its steps, models and limits, then the publication, after checking that its card named `reports/merged.json`, version 3, with the SHA-256 of the merge step's output and the repository `Silviu3369/delego-w2-test`.
  - **The result:** plan run `01a24d8b-f250-7687-a2a6-812d8c03630a` SUCCEEDED in under two minutes, with 30 of its 80 model calls:
    - the coordinator sent item 3 back with one issue (a finding that cited only a document's title), and marked it resolved after the item's second run;
    - every one of its eight runs passed `run check`, and every event chain is intact, the plan run's 22 events included;
    - the file in the repository, fetched at the receipt's commit `2a4fb36`, has the merged report's SHA-256 (`d70fab4a…`, 6,455 bytes).
  - **The window** showed the board, the coordinator's two moves "checked by Delego against the plan", and the issue's text in the untrusted voice ("found by check's model · not verified").
  - **Silviu confirmed** that he can follow the walkthrough (7 Dec 2026), and the gate's last line is ticked.

---

## M6 exit gate

**Passed on 7 Dec 2026.** Windows CI run 47703582321 (push of `708f926` to `main`) passed every job; the plan was tried from the window on 6 Dec, and Silviu confirmed he can follow the walkthrough on 7 Dec.

- [x] W4 runs end to end, scripted and once live, with its evidence recorded: T6.9 (6 Dec 2026), on Windows CI: run 47677314014
- [x] Q23 passes (plan recovery), and the recovery suite passes 20 consecutive runs with a plan in flight: T6.11 (6 Dec 2026), on Windows CI: run 47703582321
- [x] Q24 passes (ownership, hostile note, coordinator moves, the board's class filter, limits across steps): T6.11 (6 Dec 2026), on Windows CI: run 47703582321
- [x] Nothing about authority changed: the policy tests and Q4 to Q6 pass unchanged, and every step's actions were decided as before: T6.11 (6 Dec 2026), on Windows CI: run 47703582321
- [x] The fast tests of the desktop run in `check-all` and in CI (F8): T6.10, in CI's desktop job since run 47685120459, and in run 47703582321
- [x] The recovery, network and UI suites each pass 20 consecutive local runs: T6.11 (6 Dec 2026)
- [x] Silviu tries a plan from the window, and `docs/review/M6-agent-teams.md` is written and he confirms he can follow it: the plan run by Claude in the release window through computer use at his request, with both native confirmations as he chose (6 Dec 2026; T6.11's status), and his confirmation of the walkthrough (7 Dec 2026)

Then M7's task list (daily-use hardening) is written in full, using what M6 taught us: `docs/milestones/M7-daily-use-hardening.md`, written on 7 Dec 2026.
