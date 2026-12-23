# Delego — Ideas (not accepted)

Version: 0.3.1 · 1 November 2026

Proposals that are **not** part of the architecture. Nothing here is implemented unless it is moved into an ADR or a milestone task. Each idea names the trigger that should make us decide it.

**An idea taken from another product** (ADR-031) also says, in a few lines each: **Seen in** (what it does for the user, with dated public sources in `sources.md`); **Requirements** (the behaviour Delego needs, written so a test can check it); **Translation** (against the product contract §1.1, the non-goals §1.3, the security model and ADR-027: taken, reshaped or rejected, and why); **Already in Delego** (the parts it reuses); **Cheapest way** (a skill, a tool, a connector or a runtime primitive; the last needs an ADR); **Tested by** (tests, skill evals with negative cases, or a reference workload). Product names stay in the documentation, never in code, skills or prompts. Ideas accepted in v0.3.1 (fixture recorder, event hash chain, run bundle) have moved into the milestones.

| # | Idea | Decide when |
| --- | --- | --- |
| I-1 | Delego Gate: MCP proxy for existing agents | M1 gate passed |
| I-2 | Plan approvals (first use of ADR-031) | Decided 8 Nov 2026: reasons in T3.6; plan approvals at the first workload with two or more R3 actions per run |
| I-3 | Per-value provenance (CaMeL-style planner/quarantine split) | Decided 14 Nov 2026 (M5 T5.0): it stays an idea; W3 uses the run-level taint of M1. Decide when a workload needs values from untrusted content to steer actions |
| I-4 | Model report card from real runs ("can this run locally?") | M2 qualification suite works |
| I-5 | Deterministic external naming and draft-first connectors | Deterministic naming taken into M4 T4.3 (Silviu chose a private GitHub repository as the first connector, 13 Nov 2026); draft-first stays an idea |
| I-6 | Sans-IO run engine with deterministic simulation | Start of T1.8 |
| I-7 | Mutation testing gate for security-critical crates | End of T1.3 |
| I-8 | Positioning: EU / Benelux professionals | Before any public release (ADR-025) |
| I-9 | A native confirmation that stray typing cannot approve | Implemented 13 Nov 2026 (M4 T4.1): a box to tick, and the approve button enabled only a second after it |
| I-10 | A run that waits for its account and goes on after a new token | Decided 14 Nov 2026: ADR-033 (an `AWAITING_ACCOUNT` operation status), built in M5 T5.1 |
| I-11 | Confirm every credential write and delete by reading it back | Built 14 Nov 2026 in M5 T5.2 (ADR-021 amended) |
| I-12 | Agent plans: agents coordinated by a plan Core runs, with an optional reviewer | Accepted 21 Nov 2026 (Silviu) into M6 Agent teams (`milestones/M6-agent-teams.md`), with I-13 and I-14 |
| I-13 | The shared state of one piece of work, known to each of its agents | Accepted 21 Nov 2026 (Silviu) into M6 Agent teams |
| I-14 | Agents that work together without overlapping: who does what, how they talk, what they share | Accepted 21 Nov 2026 (Silviu) into M6 Agent teams; its phases A to D are M6's tasks |
| I-15 | Organizational knowledge: a governed intelligence layer for a team or a company | Step 1 accepted 11 Dec 2026 (Silviu, M8 T8.0) as M8 (`milestones/M8-organizational-knowledge.md`): W5 and ADR-035 for an entity layer; its read connector taken into M9 (Silviu, 18 Dec 2026, `milestones/M9-sources-that-sync.md`). Steps 2 and 3 stay ideas; decide them with what M8 and M9 measured |
| I-16 | A notification clicked in the Windows notification centre opens Delego at its item | Decided 11 Dec 2026 (Silviu, M8 T8.0): stays an idea until he installs Delego for his daily use, which is M10 T10.13 (Silviu, 23 Dec 2026); decide then |

---

## I-1 — Delego Gate

A local MCP proxy, reached over stdio (no TCP port, consistent with ADR-001), that existing MCP clients (any desktop assistant, coding agent or IDE that speaks MCP) use as their server. Every tool call passes through Delego's policy, digest-bound approvals, ledger and receipts before reaching the real tool or MCP server.

- **Why.** Reuses almost all of M1 and gives real daily use months before the M3 UI. It also shows that Delego's value is the control layer, independent of which agent or model sits on top (ADR-027).
- **Constraint.** Delego does not see or build the client's model context, so every call is treated as tainted (refinement 1 in `security.md` §3); only fixed-destination grants or fresh approvals allow R3.
- **Cost.** A stdio MCP server surface, mapping MCP tool calls to `ActionRequest`s, and approval UX outside the client (native confirmation).

## I-2 — Plan approvals

First use of ADR-031 (capability intake), written at M3 T3.5 (8 Nov 2026). Approve a list of N exact actions (N digests shown individually) in one decision, instead of N interruptions. Each digest is still consumed once. Pair with plain-language policy reasons ("needs approval because the run read a web page and this sends data to a new destination") and a preview or diff for every R3 tool.

- **Seen in.** Agentic coding assistants let the user approve a plan once and then act with fewer interruptions (`sources.md`, "Plan approvals"). In one, the assistant explores without editing, presents a written plan, and approving it switches the session's permission mode for what follows (for example accepting edits automatically, or still asking for each edit). In another, approvals are per action, some commands are allowed ahead of time by rules, and an approval request can be sent to a reviewer agent instead of the user. What the user gains: one decision about the intent, then work without a prompt for every step.
- **Requirements** (each one a test):
  1. One native confirmation lists N exact actions, each with tool, destination, account, payload summary, the start of its digest and the plain-language reason it needs approval; N is capped (10) and a longer list is refused, not shortened.
  2. Each approved action authorises exactly one operation of the same run with exactly that digest, once, before the plan's expiry and under the same policy version; a second operation with the same digest needs a new approval.
  3. An operation that differs in anything its digest covers (a destination, an argument, an artifact version) is not covered and waits for its own approval, as today.
  4. Denying the plan denies every action in it; entries not used before expiry lapse and are recorded as lapsed.
  5. The approver, the plan and each consumption are in the run's event chain, so the run bundle shows which approval each operation used.
- **Translation** (product contract §1.1, non-goals §1.3, `security.md`, ADR-012, ADR-027):
  - *Rejected:* approving a prose plan as authority for whatever follows. A plan in words binds to no digest; the model may do something else than it wrote, and ADR-012 allows an approval only for the exact digest it was given for, once. Also rejected: a reviewer model deciding approvals, because a model never authorises ("models propose, policy authorises", `architecture.md` §4).
  - *Already covered differently:* commands allowed ahead of time by rules are Delego's standing grants (scoped by tool, operation, connection, destination, parameter bounds, data class and expiry; `architecture.md` §9), decided by the policy, not by the model.
  - *Reshaped:* the plan is a list of exact actions that the run declares before acting; Delego canonicalises and digests each, the policy decides each, and only the actions that need approval are shown together in one native confirmation. The rule "one approval, one exact digest, once" stays; what changes is that an approval may exist before its operation does, so ADR-012 needs an amendment (its own ADR).
  - *Taken as is:* the plain-language reason. The policy already records why an action needs approval (`SideEffect`, `TaintedEgress`, `crates/delego-policy`); the confirmation and the Approvals screen can say it in words, with no change to any rule.
- **Already in Delego.** Digest-bound approvals consumed with the dispatch transition (ADR-012), the native confirmation rendered from Core's record (T3.4), standing grants, the policy's approval reason, the event chain and the run bundle.
- **Cheapest way.** Two parts. (a) Plain-language reasons: a field in Core's approval record and a line in the confirmation and the Approvals screen; no new rule, fits T3.6. (b) Plan approvals: a runtime primitive (a plan the run declares, approvals created for its digests before their operations, consumption by digest), with its own ADR amending ADR-012. Not a skill: a skill cannot change who may authorise.
- **When it pays.** Only when runs need several approvals each. W1 needs none (tools up to R2); W2 (M4) needs one per run (publish one artifact). Trigger: the first workload with two or more R3 actions in one run, or users reporting that approvals interrupt too often.
- **Tested by.** Policy and ledger tests for requirements 2–4 (each digest once, a changed argument not covered, expiry, policy version, denial of the whole plan); the native confirmation listing every action, through the real window as in T3.4; skill evals with negative cases (a model that deviates from its declared plan waits for a normal approval and gains nothing).
- **Decision** (Silviu, 8 Nov 2026): part (a), plain-language reasons, is built now, in M3 T3.6. Part (b), plan approvals, later, with its own ADR amending ADR-012, when the trigger above is met. The prose-plan form and approval by a reviewer model stay rejected.

## I-3 — Per-value provenance

Run-level taint makes almost every real run tainted, so almost every R3 action needs approval. A CaMeL-style design (Google DeepMind, 2025) splits the work. A privileged planner model never sees untrusted data and writes the control flow. A quarantined model processes untrusted data and returns values, never calls tools. Each value then carries its provenance, and policy can say "the destination came from the user's task" instead of "the run is tainted". This fits Delego's code-controlled workflows. It needs research and a W3-sized workload to prove it.

## I-4 — Model report card from real runs

Shadow runs: the same task (new run, same pinned inputs, no side effects) on another model, compared automatically against the acceptance criteria. Qualification then comes from the user's own work, not only synthetic checks, and Delego can say "W1 passes 28/30 on local model X; this workspace could run locally". This makes "any model" concrete and measurable.

## I-5 — Deterministic external naming and draft-first connectors

- Derive the external resource name from the operation id. Reconciliation then becomes a lookup: a file created at a path derived from the operation id in a private repository (a second create fails, a read confirms), or an email with a `Message-ID` derived from the operation id, reconciled by searching the sent folder.
- Draft-first connectors: Delego prepares a draft in the target application and the user presses send there. This gives value without R3 in the pilot.
- **Status (13 Nov 2026, M4 T4.3).** The first part is built for the repository connector: the file's path comes from the operation's idempotency key, a second create of the same operation is refused by the service (confirmed live) and found by reading the path, and reconciliation is that read.

## I-6 — Sans-IO run engine with deterministic simulation

Write the run engine like the policy crate: a pure state machine `(state, event) → (state, commands)` with all I/O at the edges. Then a seeded simulator can explore thousands of event orders and crash points instead of the six fixed kill points of Q1, and replay any failure from its seed.

## I-7 — Mutation testing gate

Run `cargo-mutants` on `delego-policy`, `delego-ledger` and canonicalisation. Gate: no surviving mutants in `delego-policy`. Branch coverage (T1.3) shows that lines run, not that the tests would notice a wrong result. Mutation testing does, whoever wrote the code.

## I-8 — Positioning: EU / Benelux professionals

Accountants, lawyers and consultants who must keep client data confidential. Local models, enforceable data residency and an exportable, verifiable run record (Q21) answer "did confidential data leave this PC, and can you prove it?". Check any legal claim (GDPR, AI Act) with a qualified source before using it in marketing.

## I-9 — A native confirmation that stray typing cannot approve

**Found (9 Nov 2026, T3.6b).** The confirmation of ADR-012 takes the keyboard focus when it opens. Its default button is Cancel, so a reflexive Enter does not approve, but **Tab then Enter does** (checked on test data with a fake tool: the approval was recorded and the run went on). In the window tests, typing done on the same computer at that moment reached the dialog and approved Q8's action; one recorded answer even contained the typed words. A compromised WebView could open the confirmation while the person types in another program, so stray keys could complete an approval the person never read.

- **Requirement.** For a short time after it appears (for example one second), no input approves; and the approve control is never reachable by Tab plus Enter alone (for example: it is not in the tab order, or it needs a deliberate press of a named button). Tested by a window test that sends Tab, Enter, Space and letters right after the dialog opens and checks that nothing is decided.
- **Cheapest way.** In `delego-win`'s task dialog: start with the approve button disabled and enable it after a delay, through the task dialog's callback (button enabling and a timer are documented task dialog features; to verify on docs before use). The window tests would then wait for the button to be enabled before pressing it.
- **Where.** Silviu decided (9 Nov 2026): with M4's "native confirmation buttons name the action" (`ux.md` §9), which changes the same dialog, before the first real R3 action.
- **Status (13 Nov 2026, M4 T4.1).** Implemented as Silviu chose: the approve button stays disabled until the person ticks "I have checked this action and its destination", and for one second after; unticking disables it again; the dialog's callback refuses the button while it is disabled. Tab then Enter reaches only "Not now", the default. Tested by `t41_stray_typing_cannot_approve_the_native_confirmation` (`tests/integration/main.rs`), which failed on the old dialog first (`security.md` §5.3).

## I-10 — A run that waits for its account and goes on after a new token

**Found (13 Nov 2026, M4 T4.3 to T4.6).** When the service refuses an account's token (expired, revoked, without the permission), the connector's call fails for good: the operation is FAILED, the run ends without publishing, and the task page says to enter a new token and hand the version over again (a new task, a new approval). The M4 task list wanted the run to wait for the account instead.

- **Requirement.** A refused token (or an account removed or changed) makes the run wait with `CONNECTION_REQUIRED`, showing which account and why; entering a new token for that account queues the run again; the same step is dispatched again only after a new approval of the same digest, and never twice if the first call's outcome was not definite. Tested with the fake repository (a 401 answered, a token entered, the run going on, one file).
- **Cheapest way.** A tool failure class for "the person must fix the account" (the effect certainly did not happen); the dispatcher ends the attempt and returns the operation to a state that can be dispatched again, which changes the operation state machine of M1 (`architecture.md` §8.3.1: today DISPATCHING never goes back) and so needs an ADR; the engine waits `CONNECTION_REQUIRED`; "Enter the token…" tells Core, which queues the waiting runs of that account.
- **Where.** Silviu decided (13 Nov 2026, T4.6): deferred to M5, with the state machine change discussed as an ADR. Until then the task page shows the failure, its reason and what to do.

## I-11 — Confirm every credential write and delete by reading it back

**Found (14 Nov 2026, M4 T4.8).** The recovery suite failed once in 20 runs. A fake account token stored by one test was missing when the worker read it 30 s later (5 reads, 20 ms apart, all "not found"), while other tests stored and deleted their own tokens. Nothing was published: the call needs the token, and the operation failed before any request. The test, though, expected a publication.

A spike outside the repository (synthetic names, every credential deleted after) then wrote, read and deleted generic credentials from several threads and processes at once:
- credentials whose delete had succeeded were there again afterwards (23 of them, in the in-process and multi-process runs alike);
- in one run of four processes, one process's credentials, written once, read as missing for all 25 s;
- with one writer and only readers, nothing was lost.

ADR-021 knew only a short stale read (10 to 100 ms) during a replacement. The exact mechanism is not known.

- **Requirement.** A token a person enters is stored only if it reads back as entered. Removing an account says its token is deleted only if it then reads as absent. Either failure is shown with what to do, never as success. Tested against a credential store that loses or undoes a change.
- **Cheapest way.** In `delego-win`'s credential functions (or `delego-secrets`): after a write, read back until it holds (writing again if not), for a bounded time; after a delete, read until absent. A careful spike of what Windows does under concurrent changes comes first, to size those bounds. ADR-021 amended.
- **Where.** Silviu decided (14 Nov 2026, T4.8): decided in M5, after that spike. Until then the tests change credentials one at a time and confirm each change (`apps/engine/tests/common/mod.rs`, `credential_lock`). A token missing at a call fails the operation before any request (`credential_unavailable`), so nothing is sent without it.

## I-12 — Agent plans: agents coordinated by a plan Core runs, with an optional reviewer

Silviu's question (17 Nov 2026): can Delego have an orchestrator that guides the agents and makes sure they do what they should, as an option?

- **Seen in** (`sources.md`, "Agents that work together"). A central model splits a goal at run time, briefs worker agents, combines their work, and in some systems keeps a plan and a progress record and re-plans when stuck (orchestrator-workers; a task ledger and a progress ledger). A second model critiques the first in a loop (evaluator-optimizer). What the person gains: one goal in, several agents' work out, checked before it reaches them. What the same sources measured: about 15× the tokens of a chat; most gain on broad, parallel work and little on work where every step depends on the others; failures that come from the design (unclear roles, agents that disagree, weak verification) more than from the models; agents in parallel that make conflicting assumptions; an injected instruction that spreads from one agent to the next; model judges with position and self-preference biases.
- **Requirements** (each one a test):
  1. A plan is a stored, versioned definition: steps, each naming an agent and its brief, the exact outputs it takes from earlier steps, the checks it must pass, and the plan's own limits (model calls, tokens, rework rounds, deadline). Core refuses a plan whose step could not take its inputs: an input above the step's data class, or a tool its agent does not have.
  2. Running a plan creates ordinary tasks (as routines do, ADR-019), linked to the plan's run. A step starts only when its inputs exist as exact artifact versions that passed their checks; each step's task is created once, also across a crash and a restart.
  3. No model chooses the next step while a plan runs: the order is the plan's. A step that fails stops the plan and asks the person.
  4. A review step is an agent with tools up to R2 that writes a review: findings, each with its passage. It authorises nothing and is never the only check. It can send its findings back to the step it reviews for at most the plan's number of rework rounds; after that it is shown to the person.
  5. A plan proposed by a planning agent is a draft. It runs only after the person approves it, and it is pinned by digest; a changed plan is a new version that needs approval again.
  6. The plan's limits hold across its steps: when one is spent, no further step starts.
  7. Nothing about authority changes: every action outside Delego in every step still goes through the policy, its approvals and grants; every step's run is tainted from its first model answer, as today.
- **Translation** (product contract §1.1, non-goals §1.3, `security.md` §3, ADR-012, ADR-019, ADR-027, `ux.md` §4.5):
  - *Rejected:* a model that directs the other agents while they work. It would read their untrusted outputs and then decide what runs next, the pattern the prompt-injection literature says to avoid, and `ux.md` §4.5 already says the Workflows canvas "never implies a model directs other agents". Also rejected: a model judge as a gate (its verdict can be wrong in measured ways, and "models propose, policy authorises", `architecture.md` §4), agents that message each other freely (ASI07, Prompt Infection), and A2A for now (Delego's agents run inside one Core).
  - *Reshaped:* the orchestrator becomes a **plan** that Core runs, deterministically. The plan may be written by the person or proposed by a planning agent from the person's goal before any untrusted data is read (plan-then-execute), and the person approves it. The critic becomes a **review step**: advisory, bounded, shown to the person; the checks by code (Q10) stay the gate. A reviewer on another model than the producer avoids self-preference.
  - *Taken as is:* the brief each step needs (objective, output format, tools and sources, boundaries), outputs passed as references (Delego's hand-over passes an exact artifact version), and resuming from the recorded state after a crash.
- **Already in Delego.** Agent definitions with their envelopes (T5.3), the hand-over of an exact artifact version (M4), follow-up links between tasks, checks by code (Q10, W3's table check), budgets per run, durable runs and recovery (M1), the Workflows place in the app (`ux.md` §4.5), routines that create ordinary tasks (ADR-019, T5.9).
- **Cheapest way.** A runtime primitive in Core, so an ADR: plan definitions and plan runs (two tables and events), a plan executor beside the routine scheduler of T5.9 (both create ordinary tasks), the Workflows canvas showing real steps (T5.10's screen grown). A planning agent and a reviewer agent are then ordinary agents with skills (a plan schema, a review schema), not new mechanisms. Steps in parallel need T5.19.
- **Tested by.** Recovery tests in `tests/recovery/` (a crash between steps creates each step's task once; a plan resumes); policy tests showing nothing changes about authority; a review step that cannot approve or widen anything; skill evals with negative cases (a document telling an agent to add a step, skip the check or send elsewhere gains nothing); a window test of a two-step plan with a review; the limits across steps.
- **Open for Silviu.** Whether approving a plan needs the native confirmation (it authorises no action outside Delego, but it starts several runs that spend the model budget); the first workload that pays for it (for example W1 → review → W2).
- **Decided** (Silviu, 27 Nov 2026, ADR-034). Approving a plan is completed in the native confirmation. The first workload is W4: several Investigators, checked by the coordinator, merged and published through W2 (M6 T6.9).

## I-13 — The shared state of one piece of work, known to each of its agents

Silviu's question (17 Nov 2026): when two or more agents work on different things that belong together, can each know what the others did?

- **Seen in** (`sources.md`, "Agents that work together"). Agents that do not see each other's work make conflicting assumptions ("share context"); a lead agent keeps its plan in memory and subagents pass references to their work; a shared blackboard instead of a memory per agent. Measured against it: memory and context poisoning that lasts long after the injection (ASI06), one injection carried into later sessions through memory, inter-agent messages that misdirect other agents (ASI07).
- **Three different things, three answers:**
  - *Lasting facts* ("this client reports quarterly"): curated memory, T5.7–T5.8, kept only on the person's yes, with its source, for the whole workspace. Nothing new.
  - *The state of one piece of work*: what each agent did, is doing or waits for, and what it produced. This idea.
  - *Messages between agents*: rejected (ASI07, Prompt Infection).
- **Requirements** (each one a test):
  1. The work's state is written by Core from the record, never by a model: each step or task with its agent, status, waiting reason, outputs (path, version, SHA-256, data class), check results and the person's decisions.
  2. Each run of the work gets it in its context, in a slot of its own, listed in the context manifest, within a size limit.
  3. An output above the run's data class appears only as "an output you may not read", never its name's details or content beyond what the class allows.
  4. Content written by a model (an output, a summary) is never in that slot as instructions: an agent reads outputs through a tool, as untrusted data, in the untrusted slot, and the run is tainted as today.
  5. An injection in an earlier output cannot change the slot's structure or what it lists (a test with a hostile output).
- **Translation:** *Taken:* shared context, as references to exact outputs, which is what the sources found works. *Reshaped:* a blackboard where agents write becomes a record Core writes from the ledger; agents write only artifacts, which are versioned and checked. *Rejected:* agents writing to a shared memory or to each other, and memory written without the person (non-goal "automatic permanent memory", `architecture.md` §1.3).
- **Already in Delego.** The ledger and events; follow-up and hand-over links; artifacts with versions and hashes; context slots with a manifest (T2.11) and their `untrusted` slot; data classes per run; curated memory (T5.7).
- **Cheapest way.** A projection in Core over existing records (no new truth), a context slot (`delego-context`) and its manifest entry. Agents need a way to read an earlier output by reference: an `artifact.read` tool (R1, inside the run's workspace and data class), which Delego does not have yet. A "piece of work" is a plan run (I-12) or, before that, the tasks linked by follow-ups and hand-overs.
- **Tested by.** Unit tests of the projection (only recorded facts, the data-class filter, the size limit), the manifest listing the slot, a hostile output that changes nothing in the slot, and an e2e through `ctl` where a second agent's request shows the first agent's output by reference.

## I-14 — Agents that work together without overlapping

Silviu's question (21 Nov 2026): two or more agents working on things that belong together — how each knows what the others do, how they split the work, how they talk without overlapping, and what memory they share. It joins I-12 (who coordinates) and I-13 (what they all see) and adds what those leave open: the split, ownership, communication and the tiers of shared memory.

- **Seen in** (`sources.md`, "Agents that work together" and its update of 21 Nov 2026). An agent team shares a task list whose tasks are claimed under a lock and wait for the tasks they depend on; teammates message each other; the advice is that each owns different files, and that sequential work stays with one agent. A manager calls specialists as bounded tools and writes the answer; specialists return short summaries, not their whole work. Coding agents run read-heavy work in parallel and are careful with parallel writes. Measured: large gains on decomposable work, large losses on sequential work; centralised verification spreads fewer errors; teams cost several times the tokens; memory shared under per-agent read and write policies, with private and shared tiers.
- **The design, in Delego's words:**
  1. **Core coordinates, deterministically** (I-12). The work is a plan the person approves: steps, each with one agent and a brief (objective, output format, tools and sources, boundaries), the outputs it takes from earlier steps and the steps it waits for. No model decides at run time who does what next. A planning agent may propose the plan from the goal before any untrusted data is read; the person approves it.
  2. **Splitting:** by default one agent; a plan only when the work divides. Parallel steps only for read-heavy, independent work (research, extraction, review), as a *fan-out* step: the same brief over each item of a list (one per document, one per question), at most N, each its own run, then one *merge* step that combines them. Steps that act outside Delego (R3) never run at the same time within a plan.
  3. **No overlap, enforced by code, not by the agents' goodwill:**
     - each step *owns* the outputs it declares (artifact paths); Core refuses a plan in which two steps that may run together own the same output, and the dispatcher refuses an `artifact.write` outside the step's own outputs;
     - Core creates and assigns each step's task in a transaction, so no two agents ever take the same step (what a file lock does for an agent team);
     - each brief names its boundaries, and the work board (I-13) shows what each step covers, so research is not done twice.
  4. **Communication without a channel for instructions:**
     - outputs pass as exact artifact versions (hand-over, M4), read through a tool as untrusted data;
     - a step may post a **note** to the plan's board through a tool (`note.post`, R2, inside Delego): typed (a finding with its passage, a question, a blocker), bounded in size, signed by its step, and shown to the other steps only as data in their untrusted slot. A note cannot start a step, change the plan or authorise anything;
     - a question for a person goes to the person (the existing ask-the-user path), never to another agent;
     - a step that needs more from another step proposes a change to the plan; the person approves it (or, within bounds the person set, such as one rework round, Core applies it);
     - no agent messages another directly (ASI07, Prompt Infection).
  5. **Shared memory, in four tiers, each with its own owner:**
     - *the work board* of one plan: what each step did, does or waits for, and what it produced. Core writes it from the ledger, never a model (I-13);
     - *the outputs*: artifacts with versions and hashes, in the Library;
     - *the notes*: written by the steps, signed, kept with the plan, never instructions;
     - *curated memory* (T5.7): facts for the whole workspace, kept only on the person's yes. A note can be proposed as a memory item; nothing becomes memory by itself.
     Every tier is filtered by the step's data class (an item above it shows as "an item you may not read"), and every read and write is in the ledger: the private and shared tiers with read and write policies of the research, built from Delego's data classes and record.
  6. **What each agent sees:** the board in a slot of its own and the notes in the untrusted slot, each compact, with references rather than whole outputs, so context stays small (a sub-agent's summary of 1,000 to 2,000 tokens is the measured practice). The plan's decisions, and the person's answers, are on the board, so parallel steps do not make conflicting assumptions.
  7. **Checking:** a merge or review step and the checks by code (Q10) are the centralised verification the research found spreads fewer errors; a review authorises nothing (I-12).
- **The coordinator** (Silviu's question, 21 Nov 2026: should someone check and give directions?). Yes, two roles, kept apart:
  - **Core, the conductor:** it holds the plan and enforces it. It starts each step when its inputs are ready, gives it its owned outputs, keeps the plan's limits, records everything, and stops the plan when a step fails. It is code: no document can talk it into anything.
  - **A coordinator agent, the team lead:** an ordinary agent with a coordination skill, run as a step of the plan after each step (or after a fan-out). It reads the board, the notes and the outputs, always as data, and checks the work against the step's brief and checks. It gives directions only as **moves from a closed list**, each a structured call that Core validates against the plan before applying it:
    - send a step back for rework, with its findings (within the rework rounds the plan allows);
    - mark a finding as resolved or open, on the board;
    - ask the person a question;
    - propose a change to the plan (a step added, removed or re-briefed), which the person approves;
    - recommend that the plan stops, which Core does at once (stopping never needs approval);
    - choose which step runs next among those the plan allows and whose inputs are ready, and add an item to a fan-out within its limit: the freedom a lead agent has to decide what happens next, only over steps the person already approved.
    It cannot approve an action, add a tool, widen a data class, send anything off the machine, or change the plan by itself. Its text reaches other agents only inside a move, as data, under a sentence Delego writes ("revise your output to address these findings"), never as its own instructions.
  - **Why so:** the research found that centralised verification spreads fewer errors, and the coordinator agent gives that; the prompt-injection research found that a model reading untrusted outputs must not decide what runs, so its directions pass through Core's closed list and the person.
- **Where it goes in the architecture** (each piece in the crate whose rules it follows):
  | Piece | Where |
  | --- | --- |
  | Plans, plan versions, plan runs, steps with their owned outputs and dependencies, notes; their events on a plan stream | migrations and `delego-ledger` (a `plans` module: one transaction for each move, as for runs today) |
  | The executor: starting steps as tasks, fan-out and merge, limits across steps, applying the coordinator's moves | `apps/engine` (a `plans` module beside the routine scheduler of T5.9) |
  | A step's owned outputs in its run, and the refusal of a write outside them | `delego-runtime` (the pinned configuration) and the `delego-tools` dispatcher (`RunContext`) |
  | `artifact.read`, `note.post`, and the coordinator's moves as tools | `delego-tools` built-in tools |
  | The board and the notes in a run's context, listed in its manifest | `delego-context` (a board slot; notes in the untrusted slot) |
  | Who may act outside Delego | `delego-policy`, unchanged: every step's actions are decided as today |
  | The planner, coordinator and reviewer skills and agents | first-party skills and agents (`delego-skills`, `apps/engine/src/first_party.rs`, T5.3) |
  | Notes proposed as memory | `delego-memory` (T5.7) |
  | Plans, their steps, board and notes on screen; approving a plan | the desktop's Workflows place (`ux.md` §4.5) and a run's page |
  | Several steps at once | the worker of T5.19 |
  An ADR records the plan as a runtime primitive and the coordinator's closed list of moves before phase A starts.
- **Checked against the vendors' own guidance** (21 Nov 2026, `sources.md`):
  - *Agrees:* start with one agent; orchestration by code is more predictable in speed, cost and results, and the code patterns (chaining, an evaluator loop with a stop, parallel independent agents, routing on a structured output) are the plan's steps, the coordinator's rework rounds and the fan-out; structured outputs between agents remove free channels for injected instructions, as the coordinator's closed list of moves and typed notes do; a plan the person reviews and approves before anything runs, permissions per action, stopping conditions, and limits on what each agent can do so a successful injection achieves little.
  - *Stricter than one vendor:* in the managed agents described, agents share one sandbox, file system and credentials and the lead agent decides what runs next. In Delego each step owns its outputs, sees only its data class and acts under its own authority, and the lead chooses only among steps already approved.
  - *Not taken:* approving every read as well (one guide's advice): Delego's policy already decides reads and egress per action.
  - *Open in the vendors' own words:* how a person understands and steers delegated work. The work board and the Workflows screen are Delego's answer, to be tried with Silviu.
- **Translation:** *Taken:* a shared task list with claimed tasks and dependencies, ownership of outputs, summaries instead of raw output, parallelism for read-heavy work only, centralised verification, private and shared memory under policies. *Reshaped:* the lock becomes Core's transaction, the mailbox becomes typed notes shown as data, the lead agent becomes the plan plus a merge step, and memory policies become data classes and the ledger. *Rejected:* agents messaging each other freely, a model directing other agents at run time, and memory written without the person.
- **Phases** (each its own tasks, decided at M6 planning):
  - A. Sequential plans: steps, the board, declared outputs and their enforcement, notes, and the coordinator agent with its closed list of moves. Needs T5.9 (workflow definitions) and an `artifact.read` tool.
  - B. Fan-out and merge for read-heavy steps. Needs T5.19 (a worker that drives several runs).
  - C. Plans proposed by a planning agent, and plan changes proposed by steps, approved by the person.
  - D. Notes proposed as curated memory. Needs T5.7.
- **Tested by.** Ownership: a plan with two concurrent steps owning one output is refused, and a write outside a step's outputs is refused. Claiming: each step's task is created once, across crashes (recovery suite). Notes: a hostile note (an instruction to send data elsewhere, to skip a check) changes no authority, starts no step and appears only as data. The coordinator: a move outside the closed list, or outside the plan's bounds (a third rework when two are allowed, a step it may not add), is refused; a hostile output that tells it to approve something gains nothing. The board lists only recorded facts, filtered by data class. A fan-out over N items creates N runs within the plan's limits, never more. Cost: the plan's limits hold across all its steps.
- **Open for Silviu.** The first workload (for example several Investigators on separate documents merged into one report, then W2); how many parallel steps a plan may have (the sources start at 3 to 5); whether notes are kept after their plan ends.
- **Decided** (Silviu, 27 Nov 2026, ADR-034), each as recommended:
  - W4 is the first workload.
  - At most 3 steps run at once, only steps up to R2.
  - Notes stay in the plan run's record, read-only, never shown to another plan.
  - The coordinator's moves are the seven above.
  - The phases are M6's tasks T6.1 to T6.8.

---

## I-15 — Organizational knowledge: a governed intelligence layer for a team or a company

**Decided 11 Dec 2026 (Silviu, M8 T8.0):** step 1 below is M8, with W5 as its workload and ADR-035 for the entity layer. SOURCE relations are imported by code, INFERRED ones are confirmed by the person in batches, and an answer's chain of impact rests only on SOURCE and CONFIRMED relations. Steps 2 and 3 stay ideas.

**Decided 18 Dec 2026 (Silviu, M9 T9.0):** step 1's read connector is M9, "sources that sync": one folder of a repository kept in sync on demand and by a routine, its content untrusted, one data class per source, a change marking the relations it touches for the person to decide (W6, ADR-036). Freshness, which M8 did not measure, is measured there.

Silviu's idea (25 Nov 2026), discussed and kept as an idea, to develop if the occasion arises; the current plan (M5, then M6 and M7) does not change. The question: can Delego evolve into the governed intelligence layer through which an organization understands its own knowledge, operations, relationships and processes, independent of any AI model? The answer recorded: yes, in steps, as long as Delego stays a system of verified evidence and relations in which the model reads and proposes, never an oracle that "knows" the company. The proven risks are not the model but source-level permissions, the accuracy and freshness of what is kept, and the move from one user to many.

- **The vision.** A company connects its sources step by step (Microsoft 365 and email, ERP, CRM and ticketing, documents and contracts, IT inventory and monitoring, the organization chart, customers and suppliers, past decisions and incidents). Delego builds a structured understanding (who is responsible for a process, which systems support it, who depends on them, which contracts and policies apply, what a change in one place affects elsewhere) and answers questions such as "which processes depend on this server?" with cited evidence, reasoning across dependencies and stated uncertainty. Specialised agents (IT, security, HR, finance, logistics, operations, management) share that foundation only within their own authority.
- **Already in Delego** (established decisions):
  - knowledge independent of the model: ADR-027 and the product contract's promise 8 (the data stays readable and exportable without Delego);
  - provenance: a context manifest per model call, the hash-chained event record, receipts, citations checked by code;
  - curated memory (ADR-017, M5 T5.7): a model only proposes, the person keeps, corrects or rejects; supersession, expiry, review when a source changes. This is the split between authoritative facts and AI interpretations the vision asks for;
  - versioned sources with a data class each, and retrieval whose scope is part of the query (§13.4);
  - relations as a projection over relational records, model-proposed relations labelled `INFERRED`, no graph database unless measured traversals fail (ADR-020, §17);
  - procedures as versioned skills and routines (Agent Studio, M5 T5.13); scheduled reads (routines, M5 T5.9);
  - governance: data classes and localities (ADR-016), the policy, approvals, native confirmations, disabled tools, agents that only narrow their skill's tools, prompt-injection defences; agent teams with a work board and typed notes planned in M6.
- **The gaps, hardest first:**
  1. **Identity and many users.** Delego is one user on one PC (§2); multi-user and cloud-hosted operation are non-goals (§1.3), and the trust boundary is the Windows user (ADR-024). A department needs people's identities, groups, roles and departmental isolation: new ADRs touching ADR-001, ADR-002 and ADR-024. This is a fork in the architecture, not an increment.
  2. **Source-level permissions.** Every indexed passage must carry its source's permissions and follow their changes, or Delego becomes an oracle that leaks documents. Today a scope is a workspace and a data class.
  3. **Read connectors with incremental sync** (delta changes, rate limits, OAuth, ADR-022), and the choice per source between a synced copy and a federated query at question time.
  4. **An entity layer:** people, systems, processes, suppliers and contracts, relations with provenance and a validity interval, and entity resolution (two spellings of one supplier).
  5. **Validity in time in the world** (valid from, valid until), beyond today's versions and supersession.
  6. **Contradictions and staleness across sources:** research-grade; only ever proposals.
  7. **Scale:** SQLite and FTS5 suit one PC; a company may need a server and another search engine, to be measured, not assumed; embeddings only when a labelled evaluation shows misses (§13.4).
  8. **Evaluation:** labelled question sets and a ground truth; today only shape and citations are checked.
- **Challenged:**
  - a complete "digital twin" of a company is not attainable: data is incomplete and much knowledge is tacit. "What if our main supplier stopped delivering for two weeks?" needs stock, lead times and consumption from the ERP: a deterministic calculation Delego can feed with cited inputs, not a model's prediction;
  - unattended continuous extraction accumulates errors, and nobody approves tens of thousands of facts. Three tiers instead of one: *SOURCE* (structured data from the system of record, its row cited), *INFERRED* (a model's proposal, a hint only, marked so), *CONFIRMED* (kept by a person);
  - the seven kinds of memory are a useful taxonomy but not seven stores: in Delego's terms they are sources, entities and relations, curated statements (strategic ones are memory with a scope), procedures, and the event record;
  - GraphRAG's model-written community summaries are costly, go stale and carry weak provenance: only if an evaluation shows multi-hop questions failing;
  - model independence holds for what is stored; the quality of future extraction still depends on the model, which the manifests already record;
  - permission-aware enterprise search exists in large office suites; Delego's difference is governed action, verifiable provenance, any model including a local one, and proof of where data went (I-8).
- **Steps** (proposals):
  | Step | What | Needs |
  | --- | --- | --- |
  | 0 | Personal, one user (M5 to M7) | What is being built |
  | 1 | Organizational knowledge for one person, still local: entities and relations with SOURCE, INFERRED and CONFIRMED, extraction as a skill that only proposes, one or two read connectors, the bounded relationship view (M7) | A workload (W5) and an ADR for the entity layer; no new database |
  | 2 | A team or a department: first each person's own Delego exchanging signed packages of curated knowledge, verified locally; only then, if needed, a shared Core on a department server | ADRs for identity, source permissions and the trust model |
  | 3 | A company: a server, source permissions propagated, roles, retention and deletion (GDPR), central audit | Practically another edition, with its own threat review |
- **Smallest useful prototype:** an IT dependency map of a synthetic company (30 to 50 documents: an inventory of servers and applications as CSV, process descriptions, supplier contracts, incident tickets, an organization chart). Delego builds entities (server, application, process, department, supplier, contract, person) and relations (`RUNS_ON`, `SUPPORTS`, `OWNED_BY`, `DEPENDS_ON`, `SUPPLIED_BY`), each with its citation and tier, and answers "if server X fails, which processes and departments are affected, which suppliers and contracts apply, and who is responsible?" from confirmed relations, cited evidence and stated gaps. In today's patterns: a `relation.propose` tool (like `memory.propose`), approval in batches or by source for SOURCE relations, a bounded, permission-filtered `graph.neighbours` tool (R1), and an impact-analysis skill checked by code.
- **Tested by** (measurable criteria):
  - knowledge accuracy: precision and recall of entities and relations against the synthetic company's ground truth (CONFIRMED precision at least 0.95; INFERRED measured apart), entity-resolution F1;
  - answers: at least 50 labelled questions, multi-hop included; recall@k of the passages needed; for impact questions, the overlap (Jaccard) of the affected set with the truth, judged by code;
  - provenance: every claim's citations resolve to passages read in the run (today's rubric); no CONFIRMED relation without a source;
  - freshness: time from a source's change to an update or a review flag; the share of stale facts caught after a controlled set of changes; injected contradictions detected;
  - security: no passage of a forbidden source in any context manifest; a hostile document that tries to add a relation or to escalate gains nothing; data-residency tests;
  - usefulness: time to an answer against doing it by hand; answers the person rates correct and actionable; decisions asked per 100 facts, kept low;
  - model independence: the same questions on two models, one local; the knowledge store unchanged, accuracy reported per model (I-4).

## I-16 — Notification clicks from the notification centre

Found in M7 T7.15's manual part on Silviu's computer (11 Dec 2026). Delego's notifications (M7 T7.12) handle a click through `ToastNotification.Activated`, which reaches a desktop app only while the notification pops up and the app runs. With Windows' Do not disturb on, nothing pops up: every notification goes straight to the notification centre, and a click there removes it and opens nothing. Microsoft documents that a desktop app receives such clicks through a COM activator: a local COM server implementing `INotificationActivationCallback`, whose CLSID the app's Start menu shortcut names (`System.AppUserModel.ToastActivatorCLSID`) and which is registered for the user under `HKCU\Software\Classes\CLSID\{…}\LocalServer32` (learn.microsoft.com, "Respond to toast activations"; to be checked against the current documentation before building).

- **Requirements** (each checkable by a test): a click on a Delego notification in the notification centre brings the window of the data folder it came from forward at its item, whether that desktop runs or not; a click never starts Delego on another data folder (above all the default one); the activation's arguments are Delego's own (the item's kind and id, the data folder's identity), never text a model wrote, and are checked like any other input; an item that no longer waits opens its page and says so; the uninstaller removes the registration.
- **Cost.** COM server code in `delego-win` (unsafe, reviewed by an independent reviewer), the installer's shortcut property and registry entries, and a desktop start that hands the activation to the running instance of that data folder (the single-instance link of T7.12).
- **Until then.** The tray icon's count says what waits; clicking it opens Delego (`ux.md`).
- **Decided 11 Dec 2026** (Silviu, M8 T8.0): not built in M8. It is decided again when Silviu installs Delego for his daily use, at M10's end (T10.13).
