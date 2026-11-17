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
| I-12 | Agent plans: agents coordinated by a plan Core runs, with an optional reviewer | Proposed 17 Nov 2026 by Silviu; decide at M6 planning, after T5.19 (several runs at once) and T5.9 (workflow definitions in Core) |
| I-13 | The shared state of one piece of work, known to each of its agents | Proposed 17 Nov 2026 by Silviu; decide with I-12, after T5.7 (curated memory) |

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
