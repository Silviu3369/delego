# Delego — User experience

Version: 0.1 · 8 November 2026
Status: **Accepted by Silviu (8 Nov 2026, ADR-032).** Nothing here is built until it is a milestone task.
Companion documents: `architecture.md` §1.1 (product contract), §16 (Command Center), `security.md`, `decisions.md` (ADR-008, ADR-012, ADR-014, ADR-028, ADR-031, ADR-032), `sources.md` ("UX research for the Command Center").

This document says what the desktop app is for, how it is organised, what each screen shows and which rules the interface must keep. It was reached through prototypes compared with Silviu (6–8 Nov 2026) and a pass over public research on human–AI interaction and agent interfaces. The prototypes are private Claude artifacts, kept outside the repository:

| Prototype | What it shows | Link |
| --- | --- | --- |
| Delego Platform (chosen direction) | Control room, Work, Agents with Agent Studio, Workflows, Connections, Library, Permissions | https://claude.ai/artifact/4k8hkaJzGojvzPT4QWdY4r |
| Delego Agents (research pass) | The four voices, the brief, evidence lines, the technical record, the global stop | https://claude.ai/artifact/VHHGoZdJXVpyRkndAyA9YZ |
| Calm Control (first round) | The calm visual tone that was kept | https://claude.ai/artifact/CqMpEYgTrwb8iYes8QVEwg |

The prototypes run on simulated data. Where a prototype computes something in the page (a policy verdict, an agent's authority), the real app gets it from Core (§9).

---

## 1. What the app is

Delego is an **agent platform**, not a chat assistant. A person builds agents, assigns them work, supervises that work and governs what the agents may do. The app is the control surface for that: it renders state that Core owns, submits commands, and asks for the decisions only a person may take (ADR-008).

- **The unit of work is a task assigned to an agent**, not a message. A task has an assignment, a brief, one or more runs, an output and a record. Typing a request in plain words is one way to fill in an assignment; it is never the state model (`architecture.md` §1.1).
- **Users:** professionals whose documents matter (the positioning in `ideas.md` I-8), with Silviu as the first user. The interface speaks plain language and keeps the technical truth one click away.
- **What the person must always be able to answer at a glance:** what needs me, what is each agent doing, what came back, and what may each agent do.

## 2. Principles

Each principle is a rule for review. The sources are in `sources.md`, "UX research for the Command Center".

1. **Work first, and you can talk to your agents.** Work is assigned through a structured form (agent, objective, inputs, expected output, limits) with suggested starting points, because free text alone is hard for many people to write well (the "articulation barrier"). Beside it, the person can **talk to an agent** at any time: tell it what to do, ask it to clarify or explain, and answer its questions (§4.3a). The conversation is how work is specified and clarified; it never replaces Delego's state (`architecture.md` §1.1), and no message creates authority.
2. **Four voices, always distinct.** Your words; the agent's words (model text, labelled "written by the model", never carrying buttons); Delego's cards, drawn from Core's records and the only place with actions that change anything; untrusted content (inbox text, MCP output), marked "not verified" and quoted, never obeyed. A model or a document can write anything, including fake instructions to approve; only Core-drawn cards act.
3. **Intent preview before anything runs.** Every task starts with a **brief** that Core composes and checks: inputs, where their data may go, what the agent may do without asking, what it must ask, what it never does, when the task is done (its acceptance criteria) and its limits. The person starts, changes or discards it. The brief shows authority, not an invented step plan: the model decides its steps as it works and policy checks each one.
4. **Authority visible before, during and after.** Before: the brief. During: every step says, in plain words, why it was allowed. After: the technical record and the activity log.
5. **Calibrated trust, not maximal trust.** Outputs say what the check proves and what it does not ("every citation is real and was read; the conclusions are not proved"), how many claims rest on untrusted text, and which gaps the documents leave. Agent records show failures as well as successes. No self-reported model confidence is shown: it is not calibrated.
6. **Confirmations are rare, specific and safe by default.** Delego asks only for actions outside Delego and for untrusted data leaving the machine. The native confirmation names the exact action and destination, its buttons name the action ("Send to ops@example.test", "Not now"), and the safe button is the default (ADR-012). Since M5 T5.16 the same confirmation completes the three changes that widen where data may go: adding a provider, allowing a data class somewhere new, adding an account ("Add remote", "Allow CONFIDENTIAL to REMOTE"). Narrowing needs none.
7. **A person can always stop the work.** A global "Stop all work" control stops every live task before its next step; nothing done is undone and waiting questions are withdrawn. Each task also has its own Cancel.
8. **Trust grows step by step.** Every agent starts by asking. Standing permissions (grants) let one narrow kind of action happen without asking, with an end date and a revoke button. Delego may offer one after several identical approvals; it never creates one by itself.
9. **Calm by default.** Colour carries meaning only: amber only when an agent needs the person, red only when something stopped. Windows notifications only for "an agent needs you" and "an agent finished", with a quiet mode, and a notification handled in the app is removed.
10. **Grows without changing shape.** Every object (agent, task, output, document, skill, model, connection, workflow) has the same four forms: a row, a card, a page and a peek beside the page. A new capability adds objects, not new kinds of screens.
11. **Clear words, still technical** (Silviu, 8 Nov 2026). The clear term first and Core's own term beside it, so the person learns both and can match the record: "reads only (R1)", "writes inside Delego (R2)", "acts outside Delego (R3)"; "Succeeded (SUCCEEDED)"; "fingerprint (digest)"; "Internal (INTERNAL): its text goes only where your data rules allow"; an event as "The worker released the run (run.lease_released)". Locality reads "on this computer / on your network / online (LOCAL / LAN / REMOTE)". Identifiers (run ids, hashes) stay visible but secondary.

## 3. Structure

```
Operate     Control room · Work · Workflows
Build       Agents (Agents · Skills · Agent Studio) · Connections (Models · Tool servers · Tools · Accounts)
Knowledge   Library (Reports · Documents · Memory · Knowledge)
Govern      Permissions · Activity
            Watchlist (pinned objects, live) · Stop all work · Settings
            Assign work (Ctrl N) · Search and commands (Ctrl K)
```

How this maps to the screens of `architecture.md` §16:

| §16 screen | Here |
| --- | --- |
| Home | Control room |
| Run | Task page (assignment, brief, runs, output, record) |
| Approvals | "Needs you" in the Control room and on the Work board, the task page, and Permissions → Waiting for your answer |
| Models | Connections → Models |
| Skills | Agents → Skills |
| Knowledge, Artifacts | Library |
| Connections | Connections → Tool servers, Accounts |
| Routines | Workflows (a routine is a workflow with a schedule trigger, ADR-019) |
| Operations | Settings → Engine, Activity |

Personalisation is a **watchlist**: any object can be pinned and stays visible with its live state. It replaces a widget editor: it needs no widget per feature and works for every future object type.

## 4. Screens

### 4.1 Control room (home)

- System status: Core and worker, models ready or in tests, approvals in Windows.
- **Needs you**, always first and never hidden: questions from agents (approvals) and unclear outcomes with "Check what happened" (reconcile).
- **Agents**: one tile per agent with its state (working, waiting for you, idle, planned), its current task, today's counts and an Assign button; a tile to build a new agent.
- **Work in progress** across all agents: task, agent, phase, time, limits used.
- **Today**: tasks finished and checked, stopped or refused, tokens (cost with its state), times an agent asked.
- **Latest outputs**, each with its check line.

### 4.2 Work

- A board with the columns Not started, Working, Needs you, Done, Stopped; a filter per agent; search.
- **Assign work**: agent; objective (with starters); inputs (documents with their class and an inbox warning; "Add to the inbox…" takes a file through the Windows dialog and offers to name it in the objective, T3.9); expected output, from the skill; a pre-check of the data rules; limits. "Prepare the brief" creates the task and opens it.

### 4.3 Task page

- Assignment (who asked, when, what).
- Brief (§2.3), then each run: live steps with the reason each was allowed, questions, outcome.
- Output card with its evidence line; the report opens in the Library reader, each citation opening its passage in the peek.
- **Next steps**: a follow-up for the same agent (same inputs), or **hand the output to another agent** (for example the report to Courier). A hand-over passes an exact, immutable version. Built in M4 T4.6: a finished report's "Publish this version…" shows the version (path, version, hash), the account and the model, prepares the brief and starts a Courier task that follows the report's task; Courier is started only this way (not from Assign work). Its page shows the approval (what, where, on which account, the exact bytes), the receipt (repository, file, commit, published bytes' hash, the address as text, never a link) and the check by code; a publication that failed says why and, for a refused token, what to do (`ideas.md` I-10). Since M5 T5.1 (ADR-033) a refused or missing token does not fail the publication. The run waits for its account ("Needs an account", also under Needs you in the Control room and Work), and its page says which account, why, and what to do. After "Enter the token…" the run goes on and asks for approval again.
- Side panel: agent, skill, model, inputs, data class, limits used, the **technical record** (what was fixed at start, limits, event journal, chain check).
- **Related** (M7 T7.13, architecture.md §17): what Delego's records relate to the task, at most two steps away. A list grouped by relation, in headings and lists, not a drawn graph: those of the task first ("Skill it followed", "Tools called", "Documents it retrieved", "Documents given to its model", "Outputs it wrote", "Routine that started it", "Plan run it is a step of"), then, under "Through …", what is related to each of them. A task in the list opens with "Open". A task an agent's plan wrote is "A task of a plan an agent proposed", never its words. "More are related than the 50 shown" when Core found more. A task with secret data shows none and says why. The same list sits under an output opened in Library → Reports and tables ("Documents it cites", "Task that wrote it") and behind "Related" on each row of Library → Documents ("Tasks that retrieved it", "Tasks whose model was given it", "Outputs that cite it"). Fast tests: `src/related.test.tsx`.
- **Proof** (M7 T7.10): once a task ended, "Export proof…" writes its run bundle (`docs/bundle.md`) into a new folder inside one the person chooses in the Windows folder dialog, whose title names the task's data class. The card says first that the proof holds the task's content in clear at its data class, that Delego never removes it, and that anyone can check it with `delego-verify.exe`. Then it says what was written, by the new folder's own name: events, contents kept, deleted and left out, outputs.

### 4.3a Talking to agents

Silviu's requirement (8 Nov 2026): the person must be able to talk to an agent or to several, to tell them to do something, to ask for clarifications, and to answer them.

- **Where:** every task has a **Conversation** beside it (the assignment is its first message); every agent page has **Talk to {agent}**, which opens a new conversation; Assign work also accepts plain words.
- **What a message can be, and what Delego does with it:**

| The person writes | What happens | Status |
| --- | --- | --- |
| "Do this" (a new instruction) | Delego composes a brief from the message, the agent's settings and the rules; nothing runs before Start. The new task is linked to the conversation | Built (T3.6b): Assign work and Talk to {agent} start a new conversation; after a task, the conversation's composer starts a follow-up |
| "Why do you say X?", "What about Y?" (a question about the work) | A follow-up task for the same agent with the same inputs; its answer is model text with citations | Built (T3.6b): a follow-up has the same skill, model, data class and limits and names the run it follows; the report itself as an input once a skill may read artifacts (later) |
| An answer to the agent's question | The run continues with the answer recorded (`run.input_provided`) | Built (T3.6b): `run.answer`, answered in the task's conversation or in Needs you |
| "Also check Z" while the agent works | Not in Core yet: a recorded note the next model call would include in its context manifest. Until then: Cancel and ask a follow-up | Later, with its own design (runtime change) |
| Several agents at once | One conversation per task; a hand-over passes an exact output to another agent's task (§4.3) | T3.6b (follow-up), M4 (hand-over) |

- **The agent asks the person:** a model may ask a question only when the run's configuration allows `delego.ask_user` (already in Core since M1). The question is model text, shown inside a Delego card "{agent} asks you" with an answer box; the answer is the person's words, recorded as an event. Answering never approves anything: approvals stay separate and complete only in the native confirmation.
- **Voices:** the person's messages, the agent's replies (labelled "written by the model"), and Delego's cards (brief, steps, questions, approvals, outputs) stay distinct as in §2.2.
- **Data:** a message is the person's input to the task: it goes to the model only under the same data rules as the task's documents.

### 4.4 Agents, Agent page, Agent Studio

- **Agents**: the catalogue, as tiles.
- **Agent page**: Overview (now, authority), Work, Configuration, Record (finished, stopped or denied, unclear, tokens).
- **Skills**: list; import from a folder chosen in a Windows dialog; review (tools it requests, derived limit, needs, tests); run its tests; enable this exact version (T3.7).
- **Agent page** also has a **Tools** tab (§5.4).
- **Agent Studio**, in seven steps: identity (name, purpose, role icon, colour); skill; tools (the skill's tools, each of which can be switched off for this agent, §5.3); model (only models that passed the capabilities the skill needs); knowledge (documents per task, later collections); limits (capped by the skill); triggers (assignment; schedules in M5). The preview shows the agent's authority **as derived by Core** from the skill's tools and the person's rules; there is no field to type extra powers.
- Agents are shown by role and icon, not with faces or emotions.
- **M3:** agents are presets of the app (skill, qualified model, limits), labelled as such. **M5:** agent definitions stored in Core (`architecture.md` §7). Built in T5.3:
  - **Agents** and **Assign work** read Core's definitions: the version, the skill, the tools with what each may do, the default model and the limits.
  - **A task from the window names the agent** and carries only choices: the goal, the model, the data class, lower limits. Its tools, system texts and highest class come from the agent in Core (external audit F2). Assign work starts from the agent's limits and its default model, which is preselected when it is enabled, and the person may choose another model. A follow-up goes to the agent of the run it follows.
  - **What stays in the app:** the icon, the starting points and the texts about what an agent reads and hands back.
  - **Changing an agent** comes with Agent Studio, through `ctl agent update` until then. Each change is a new version.
  - **M8 T8.9:** the Cartographer ("Maps what documents state") and the Analyst ("What a failure affects") come with Delego, as the Editor and the Planner do. The app has no preset for them, so each is shown from its definition in Core with the general icon (`presetOfCore`); a plan's steps name them in Workflows (W5).
- **As built (M5 T5.13, `Studio.tsx`):** Agents → Agent Studio. "1. Write a skill": what it writes (an evidence report or a table, checked like the Investigator's or the Collator's), "Skill name (a-z, 0-9 and hyphens)", "What it is for and when to use it", "Procedure the model follows" (a starter text that shows the output's exact form and says that any other field is refused), the tools it requests (the template's, each with a box, and the tool servers' approved read-only tools, off until ticked), "Save the skill". "2. Try it, enable it, make an agent with it": each written skill at its latest version, with "Trial goal", "Model for the trial", "Data the trial may read", "Start a trial task", "Open the trial task", "Check the trial" and "Enable this version" (Core refuses it until a trial of that version passed its check by code); once enabled, "Agent name", "What it does, in a few words", "Its purpose" and "Make the agent"; the card names the agents made with that skill, wherever they were made ("Agents with this skill: …"), each with "Assign work to …". The person's agents appear like the app's own: their tiles in the Control room and among the agents, in Assign work's picker, in Work's filter by agent and in the command palette, and a task names its agent as Core pinned it. Window test: `t513_a_skill_written_in_agent_studio_is_tried_enabled_and_its_agent_runs`.
- Agent names must not copy another product's: Investigator (evidence reports), Courier (sends an exact version, M4), Collator (tables, M5), Coordinator (checks a plan's steps, M6; shown in Workflows with T6.5).

### 4.5 Workflows

- A canvas where agents are chained: trigger → agent → artifact (checked) → your approval → agent → receipt. Each node explains what it may do and what protects it.
- Work passes between agents only as exact, checked artifacts; every action outside Delego still waits for the person or a grant.
- **M4:** the person runs each step and hands over from the task page (W1 → W2). **M5:** workflow definitions and schedule triggers; a workflow creates ordinary tasks (ADR-019). The canvas shows real relations only; it never implies a model directs other agents. **M6** (ADR-034, T6.5): plans beside routines. A plan shows its steps with their agents, inputs and owned outputs. It also shows the work board and the notes, each note in the untrusted voice, and the coordinator's moves in words, each one Core checked. "Approve and run…" completes in the native confirmation.

As built (M5 T5.10, `Workflows.tsx`): Workflows lists each routine at the version that runs (or its latest), with its status ("Draft: not running", "Enabled: runs on its own", "Paused", "Stopped: it needs your review"), when it fires ("Every Monday at 09:00 (Europe/Brussels)") and next, its agent and what it may do (the tools the version recorded, each with its class in words, and "leaves this computer for …" for a request that does; M6, fourth independent review), its task, model and data, the inbox note, what happens when the PC is off or asleep ("Nothing runs; the firing is shown as missed.", or the latest missed firing once) and when a task fails, then its last ten firings ("Ran on time", "Missed: …" with Core's reason (sixteenth independent review: never a cause Delego does not know; a run whose retry was given up shows why too), "Skipped: its previous task was still running", "Nothing new in the inbox: no task", "Refused: …"), the inbox files each read and "Open the task". "New routine…" holds the form: name, agent (the Investigator by default), task, every week or day, weekday, time, IANA time zone (the window's own by default), model, data, "Read the files new in the inbox since it last looked" (on), what to do when the PC was off, retries; "Save as a draft". "Enable…" opens the native confirmation ("Let it run"), which shows from Core's record when it runs, the task, the agent with its tools and classes, the model and where its data goes, the data class, the inbox rule, what happens when the PC is off and on failure, and that it changes nothing outside Delego; "Pause" needs none; a routine stopped because its agent changed offers "Take the agent as it is now", then "Enable…". Window test: `t510_a_weekly_routine_is_made_and_enabled_in_the_window_and_runs_on_the_inbox_new_file`.

As built (M6 T6.5, `Plans.tsx`): Workflows shows **Plans** above the routines. Each plan is named by its summary in the list and read with `plan_get` (sixth independent review), shown at its latest version: each step in order with its agent and the agent's version ("1. read: Investigator, version 1"), what it may do (each tool its version recorded, with its class in words, and "leaves this computer for …" for a request that does), its task, the steps it waits for, the steps it checks as their coordinator, what it takes (each input as "the exact version it wrote"), what it owns, its model and its data; then the limits across its steps ("80 model calls, 2,000,000 tokens, 1 rework round, 60 minutes"; the form says that each run of a step is given its agent's own limits from what the plan has left, that a run holds them while it runs and gives back what it did not use when it ends (Silviu, 6 Dec 2026), and that each rework round needs room for the step and its coordinator to run again). "Approve and run…" opens the native confirmation ("Run the plan", behind "I have checked its steps, their models and its limits"); the card says that only that confirmation starts it and that it approves no action. Each of its latest three runs is a Delego card, which reads its notes, issues and moves on its own (`plan_run_get`) and keeps the run and its Stop when they cannot be read: its status ("Running", "Running, trying again by itself: …" for a step Core cannot start for a while (eighth independent review), "Waiting for you: …", "Stopped", "Done: every step succeeded"), who approved it and its deadline; **the work board** (each step's status in words, its outputs as exact versions, how many times it ran, whether it may act outside Delego); **the coordinator's moves** in Delego's words ("check sent read back with 1 issue (read-1-1); it runs again.", "check marked issue read-1-1 resolved.", "… chose … to start next.", "… recommended stopping; Delego stopped the plan."), under "Each move was checked by Delego against the plan before it applied."; **the issues** found, each with its id, step, round and whether it is resolved; and **the notes**. The text of a note, of an issue and of a stop's reason is a model's: each is in the untrusted voice ("note from read, an observation, written by its model · not verified", "found by check's model · not verified"). Every action of a run is in its card's footer: "Stop" (no confirmation: it narrows), "Try … again" for a failed step of a waiting run, and "Open the task of …" for each step's latest run. "New plan…" holds the form: the plan's name; each step's key, agent (with what it may use), task, the earlier steps it waits for, the earlier outputs it takes, the steps it checks (for an agent with the coordinator's moves), the output it owns and its data; "Add a step"; one model for its steps; the limits; "Save the plan as a draft". It starts as "read" with the Investigator and "check" with the Coordinator. Fast tests: `src/plans.test.tsx`. Window test: `t65_a_plan_with_its_coordinator_is_written_approved_natively_and_run_in_the_window`.

As built (M7 T7.2, found in W4 live): **"Change this plan…"** on a plan's card opens its latest version in the same form, as it is ("Change this plan: a new version from version 1"; Core numbers the new version when it saves it, after any a coordinator proposed, and the answer says its number), and "Save as a new version (a draft)" saves the plan's next version with `plan_update`, which Core checks as `ctl plan update`; runs already started go on as they were approved, and the new version runs only after "Approve and run…" and its native confirmation. The form keeps what it does not show (each step's config and acceptance while its agent is unchanged) and the version's model, even one not enabled now. A version proposed by an agent says so in the form. Saved, it is the person's version, but what they leave word for word stays the proposer's words (independent review of T7.2): Core says which name, task and items (`name_by`, `goal_by`, `items_by`). The version's card says "Version N is yours, changed from a proposed version. Kept word for word, so a model's words: …", shows those in the untrusted voice, and names the plan "A plan the Planner proposed, changed by you" while its name is the Planner's. Since the second independent review, a version is named so wherever the window names it (`versionName`): its card, its run's card, the run's Stop button and its steps' list; a proposed version is "A plan the Planner proposed" or "A plan step check's model proposed", and a plan whose versions are not read yet is "A plan", never the name of its latest version. Core compares the words as a person reads them, so the form's trimming does not make a kept name or task the person's. A version the form cannot hold as it is (a step owning several outputs, waiting for a later step, taking an input that is not another step's output, or steps on different models) is not opened: the card says why, and `ctl plan update` changes it. A run **past its deadline** says so on its card, with the time ("Its deadline passed at …: no step of it starts again. Stop it to end it."), and offers no "Try … again". In the **Control room**, a plan run that waits for the person or is past its deadline is a card in Needs you ("A plan waits for you", "Open Workflows"), the plan named as its Workflows card names it (never by the name of its latest version, which a coordinator's model may have written), and a task whose plan step failed its check is not Done: its row says "Its plan step failed" with the step and the reason from the plan run's record. The approval card and the native confirmation name the account or tool server by its name (`security.md` §5.3). Fast tests: `src/plans.test.tsx`, `src/home.test.tsx`, `src/approvals.test.tsx`. Window test: `t72_a_plan_is_changed_in_the_window_into_its_next_version`.

As built (M6 T6.6, `Plans.tsx`), a fan-out is shown on every surface:
- **On the plan**, a step that fans out says how it runs ("Once for each of its 2 items (at most 4), at most 3 at once: …", the items being the person's text) and what each item owns ("…-{n}.json, {n} being each item's number"). A step that takes its outputs says "each item's exact version, in item order".
- **On the work board**, it says "Runs once for each of its N items, at most 3 at once." Each item is a row of its own, with:
  - its status in words and its text (an item a coordinator added is in the untrusted voice, "added by check's model · not verified"; M9 T9.8: so is an item a sync gave, a repository's path, "a document a sync added or changed · not verified");
  - its outputs as exact versions, and how many times it ran.
- **The moves** say "check sent item 2 of read back with 1 issue (read.2-1-1); it runs again." and "check added item 3 to read; it runs as its own task.", with the added text quoted in the untrusted voice. An item's issue says "for item 2 of read".
- **In the footer:** "Open the task of read, item 2" for each item that ran, and "Try the failed items of read again".
- **The form** offers "Step N runs once for each item" for an agent whose tools stay up to R2. It then asks for the items, one per line, and at most how many items (12 for one step; a plan's fan-out items own at most 16 outputs together, which Core checks). The output path names each item with {n}; left empty, the step's runs write no file and it owns none (M8 T8.9: W5's proposals), and the plan says "Owns: no output".
- **The native confirmation** says "runs once for each of its N items (at most M), at most 3 at once".

As built (M6 T6.7, `Plans.tsx`, `RunView.tsx`), plans an agent proposed:
- **Plans** offers "Propose a plan…", which opens Assign work with the Planner. The Planner reads nothing: its task writes a plan proposal from your goal.
- **The Planner task's page** names its output "Plan proposal" and shows it as text, with its check ("Check passed: the proposal has a plan's shape."). In place of "Publish this version…" it offers "Save as a plan draft", with the model for steps that name none. Saving checks it as any plan you write; a refusal says why.
- **A version an agent proposed** says who proposed it ("Proposed by the Planner from your goal, before it read anything…" or "Proposed as a change by step check's model, in a run of an earlier version…"), with "Open the task that proposed it". Its name, each step's task and a fan-out's items are shown in the untrusted voice ("its task, written by the Planner's model · not verified"); a plan the Planner proposed is titled "A plan the Planner proposed".
- **A plan card shows each version that may run** (independent review of T6.7): your latest version, then up to three changes a coordinator proposed after it, newest first, each with its own "Approve and run…" ("Approve and run version 3…" for a proposal). A note says "A coordinator proposed a change to this plan. Your version still runs as it is…". A version you write later replaces them all.
- **A step's task page** of a version an agent proposed is titled "A task of a plan the Planner proposed", with the task below in the untrusted voice.
- **A run's card** lists "Proposed changes" ("check proposed a change: saved as version 3, a draft. Nothing of it runs until you approve a run of it.", "… Delego is checking it.", "… Delego refused it.", with Delego's reason in the untrusted voice, since it may quote the model). Its move reads "check proposed a change to the plan (proposal 1); this run goes on as you approved it."
- **The native confirmation** of a proposed version is titled in Delego's words ("Run version 2 of a plan step check's model proposed?"), labels the name as the model's ("… (its name, written by step check's model)") and says who proposed it ("Proposed by the Planner from your goal, before it read anything (its task's run …): its steps' tasks are a model's words.").

As built (M6 T6.9, `Plans.tsx`), a step that acts on an account (W4's publication):
- **The form** asks, for a step whose agent uses a connector's tool (Core's account listing names each connector's tool), "Step N account for repository.publish", listing that connector's accounts ("Reports repository: …, owner/reports"), with "Choose an account" first. A connector with no account says "It acts on an account of …: add one in Connections, Accounts, then choose it here." Under it: "Each of its actions there still asks you, in a Windows confirmation that names the account and the exact version."
- **"Save the plan as a draft"** waits until every such step has its account, and says which step needs one ("Choose an account for step publish first: its agent acts on one."). Core refuses such a plan without one, too.
- **On the plan**, the step says what it acts on ("Acts on: repository.publish on the account Reports repository (…), owner/reports", or "… on an account no longer here").
- **The native confirmation** of the plan's run names the account and its destination, as since the third independent review; the publication then asks in its own native confirmation.
- Fast tests: `src/plans.test.tsx` ("a step that acts on an account").

As built (M9 T9.9, `Plans.tsx`, `Workflows.tsx`), Workflows with sources:
- **The form** offers, for a step that runs once for each item, "Step N takes its items from a sync of a source". It then asks for no items, only for at most how many documents (12 at most; a sync with more is refused).
- **On the plan**, such a step says "Once for each document a sync added, changed or brought back (at most 12), at most 3 at once. You choose the sync when you start the plan".
- **Starting it**: "Source to take documents from", then "Sync to take documents from", which lists that source's ended syncs that gave documents. Nothing is chosen for the person, and "Approve and run…" waits for the choice. The native confirmation lists the documents.
- **A routine that syncs a source** (M9 T9.13) is made in "New routine…", which asks first what the routine does: "Give an agent a task" or "Sync a source". The second asks only for the source ("Source to sync", none chosen for the person), when, and what a missed firing does ("Nothing syncs (shown as missed)" or "Sync once, for the latest missed firing"). It says what the chosen source reads and, when it waits, what for; a source whose account was removed is named and not offered. With no source it says where to add one. "Enable…" opens the native confirmation ("Let it sync"), which shows the source from Core's record. Its card shows it by its source, what it reads and "No agent and no model takes part", with no agent, task or model; its firings say "It began a sync…" or "Skipped: its source was still syncing". Held because its source was removed, it says why and offers "Pause", not "Take the agent as it is now".
- Fast tests: `src/workflowsSync.test.tsx`, `src/routineSync.test.tsx`.

### 4.6 Connections

Models (provider, where it runs, format, qualification per capability, a paused qualification and when it continues; adding a model with its key typed in the Windows credential prompt, T3.8), Tools (the catalogue, §5), Tool servers (MCP, §5.6), Accounts (M4 T4.2: each account's connector, its one destination and its token's name; "Add an account"; "Enter the token…" through the Windows prompt; "Remove…", which says that the token stays valid at the service until it expires or is revoked there), Sources (M9 T9.9: the folders of an account's repository that Delego keeps in step).

As built (M9 T9.9, `Sources.tsx`): Connections → Sources.
- **Each source** says what it reads ("owner/repository, branch main, folder docs", or "the whole repository"), with which account, its data class and its last sync in words: "Sync 2: 1 new, 1 changed, 1 removed", "Sync 3: nothing changed", or "Sync 4 did not finish: …" with the reason. When it syncs nothing it says why and what lets it sync again: its account was removed, the service refused the account's token, or the service asked to wait until a time.
- **"What it changed"** lists each document its last sync added, changed, brought back or removed (with why), a removed file and a new one with the same content as "probably one file, renamed", and what the sync left out and why; files of another type are counted, not named. It says that what rests on a changed or removed document waits in Library.
- **"Sync now"** and **"Remove…"** need no confirmation, since they widen nothing. Removing says first that the documents are marked as removed, that their versions stay, and that nothing is deleted here or in the repository.
- **"Add a source…"** asks for a name, the account, the branch ("main" to start from), one folder or "The whole repository" (chosen as such, never by leaving the folder empty) and the data class, which nothing chooses for the person. "Add the source…" opens the native confirmation, which names the account and its repository from Core's record; its first sync follows. With no account, it says to add one first.
- **Names from a repository** (paths, a service's own words) are shown with what they hide: a direction mark or a zero-width character as `‹U+202E›`, runs of spaces counted, a long path cut in the middle.
- Fast tests: `src/sources.test.tsx`. Window test: `t99_a_source_is_added_synced_and_removed_in_the_window`.

### 4.7 Library

Since M5 T5.6 the first tab is **Reports and tables**. A table (W3) is shown as a table:
- each cell's citation opens its passage, and a cell the documents do not give shows a dash;
- under it, its gaps and **Save a CSV copy…**. The shell reads the table from Core, asks where to save it in the Windows save dialog and writes the file; the page never writes one and learns only its name.

The task page shows the same, with the check by code: "Check passed: the table and its citations hold." Collator is chosen in Assign work and in Agents like Investigator.

Reports (versions, producing task and agent, evidence, safe text preview), Documents (class, origin, version, passages; added through the Windows file dialog with a class chosen by the person, T3.7; a file for the inbox added the same way, T3.9, marked not verified once a run has read it), Memory (M5: proposed facts with their passage, kept only on the person's yes).

As built (M9 T9.9): a **synced document** says so in Documents ("Synced from the source Company: policies/leave.md · not verified"), never "added through the inbox"; one removed from its source says "Removed: no longer in its source (when). It stays listed, but no task reads it any more.", is left out of the tables to import and is not counted for new work. Wherever a document version is named (Related, Knowledge's review, a passage shown, the native confirmations), a synced one names its source, and its path when that is more than its name: "leave.md, version 2, of the source Company (policies/leave.md)". Each text of a row that has a name of its own is a paragraph, and the marking in a table's cell is no quote: otherwise Windows' accessibility tree leaves them out and a screen reader does not say them.

As built (M10 T10.7): a document **read from a PDF, Word or Excel file** says so in Documents, also when the person added it ("Read from a PDF file · not verified", with the reason: such a file may hold text one does not see when opening it), and in Related. A file of a source that could not be read says why in the reader's words Core gives ("Delego cannot read it: it needs a password"). The rest of the window for these files comes with T10.9.

As built (M5 T5.8, `Memory.tsx`): Library → Memory groups each fact at its latest version under "Proposed, waiting for your yes", "Needs a look" (a document it rests on changed, or it expired), "Kept" and "Rejected". A proposed fact is shown in the "not verified" voice ("Proposed by a task's model"), with where it comes from (a task's model, and whether that task had read content Delego cannot vouch for), its data class, "Open the task that proposed it" and "Show passage N" for each passage it rests on. "Keep it for" offers no end (the default), 30 days, 90 days or 1 year. "Keep…" and "Correct…" ("Your statement", then "Keep the correction…") open the native confirmation, which shows the statement from Core's record, where it comes from, what it rests on and until when ("Keep it", "Keep the correction"); "Reject" needs none. Earlier versions stay listed under the fact. Since M9 T9.8 a fact in "Needs a look" says why ("A document it rests on has a newer version: keeping it again says it still holds against it.", "A document it rests on was removed from its source: no longer in its source."); keeping or correcting it sends the newer versions and removals the window showed, the native confirmation names them (a removed version by the passage the fact cites of it), and the confirmation is refused, as Core refuses it, if they changed since: the page asks to look again (independent review of T9.8, finding 3). Window test: `t58_a_fact_is_kept_corrected_and_rejected_in_the_window_and_the_next_run_is_told_it`; fast test: `src/memory.test.tsx`.

As built (M8 T8.5, `Knowledge.tsx`): Library → Knowledge. **Knowledge schema**: "Add a knowledge schema…" opens the Windows file dialog (a .json file; the page never names one), each schema listed with its version, when it was added and how many relation kinds it has; "Enable" enables one, with no confirmation (as a skill); at most one is enabled. **Import relations from a table**, once a schema is enabled: a CSV document of Documents is chosen (only CSV documents are offered); "Import relations from this table…" shows how many rows it has and its first rows, as Delego reads them. Under "What each row makes" each relation is a relation kind of the enabled schema with what it says ("SUPPLIED_BY: the supplier provides or hosts it"), the pair of kinds it joins when it joins more than one, and a column of the document's header for each end ("SERVER in column"); "Add a relation" (at most 16), "Remove". "Preview" shows Core's counts in the confirmation's words (a document added through the inbox is said so: "added through the inbox: content Delego cannot vouch for"; a synced one names its source and path, M9 T9.8: "synced from the source halvren-docs (inventories/servers.csv): content Delego cannot vouch for"), the refused rows with their reasons, what changed since an earlier version and what it no longer states (each needs a look), with "and N more" past those Core lists. "Import…" is enabled only after a preview of the maps as they are; it opens the native confirmation ("Import 25 relations and 22 entities from inventory-servers.csv, version 1?", the counts, up to 10 refused rows with their reasons, each map in words, behind "I have checked the columns and what they make", button "Import"). A cell's text is the document's. Fast tests: `src/knowledge.test.tsx`. Window test: `t85_relations_are_imported_from_a_table_in_the_window`.

As built (M8 T8.7, `KnowledgeReview.tsx`): Library → Knowledge starts with what waits for the person.
- **Proposed, waiting for your yes.** What runs proposed, grouped by the document version its first passage is in ("From it-notes.md, version 1"). Each proposal is in the "not verified" voice ("Proposed by a task's model, which had read content Delego cannot vouch for · not verified"), names its ends by the names Core gives (an entity this window may not see is "an entity not shown here", never an id), says what it rests on ("Rests on passage 2 of it-notes.md, version 1") and offers "Open the task that proposed it" and "Show passage N". The person ticks proposals ("Choose all" per document) and presses "Confirm N…"; "Reject" needs no confirmation; "Correct…" opens "Your statement": a relation kind of the enabled schema, the pair it joins, and its two ends among the entities Delego records of those kinds (if the right one is not there, the person rejects the proposal), then "Confirm my statement…".
- **Entities proposed to be one.** A merge a run proposed, with its passage and task; "Keep:" chooses which entity is kept; "Merge…" or "Reject". One whose two entities the person already merged says "Already one" and offers only "Reject".
- **Said to state no relation** (M9 T9.12). Under the proposals, closed until the person opens it ("Said to state no relation: 2 documents"): the documents a task read whole and its model said state no relation, each in the "not verified" voice ("A task's model said so · not verified"), with "Open the task". It says that Delego checked only that the task read the whole document. A document leaves the list once a relation or a merge rests on it, once it changes or is removed, or once another schema is enabled. Nothing here waits for the person.
- **Needs a look.** Decided relations whose document has a newer version since the person last decided, grouped by that version ("inventory-servers.csv, version 2 is newer"), or removed from its source (M9 T9.8), grouped by that removal ("it-notes.md, version 3 was removed: no longer in its source"), each with what it rests on, "Newer since: …" and "Removed from its source: … (why)"; the person ticks those that still hold and presses "Still holds N…". One that no longer holds is corrected or rejected on its entity's page, or, for a table, the new version is imported. A proposal shows the same lines.
- **Tables changed since you imported them** (M9 T9.8). Above "Needs a look", since importing a table settles the relations its rows still state (M9 T9.10). Each CSV with a version newer than the one last imported, with where it came from ("Synced from the source halvren-docs (inventories/servers.csv): content Delego cannot vouch for") and the maps of that import ("Imported last as version 2, with: SERVER in column server SUPPLIED_BY SUPPLIER in column supplier"); "Preview", then "Import…", completed in the native confirmation. To map it differently, the person imports it under "Import relations from a table".
- **The native confirmations** are drawn from Core's own preview of the exact set: "Confirm 2 relations from it-notes.md, version 1?" ("from 3 documents" when there are several), how many a task that had read untrusted content proposed and the data class first, then up to 10 relations by their ends' names in Core's order and "and N more", the documents and the new entities confirmed with them ("New entities, confirmed with them: 1: HFX-APP09 (SERVER)"), each at most 10 and then "and N more, listed in the window", and the digest of the set; button "Confirm 2" behind "I have checked these relations and their passages". Since M9 T9.8 a confirmation also says, a line each, the newer versions ("New version: …") and the removals ("Removed from their source: … (why)") it covers; the window sends those it showed, and one added since makes Core refuse the decision: the page asks to look again. "Still holds" ("I have looked at what changed"), "Correct" ("Was: …", "Your statement: …") and "Merge" ("Merge Nordvik AS (SUPPLIER) into Nordvik Hosting (SUPPLIER)?", with a run's proposal "Proposed by a task…", its documents and its class) the same way. "Not now" changes nothing, and the page says "Not changed: …".
- **Entities**, listed by kind ("Every kind" or one kind of the schema), 500 a page with "Previous 500" and "Next 500". An entity's page shows its names, each statement with its tier and source ("As a document states it: row 4 of inventory-servers.csv, version 1", or, from a table synced or from the inbox, "As a document states it, content Delego cannot vouch for: …"); the entities merged into it ("Read as it, since you merged them") with "Undo the merge" (no confirmation); its relations under "As your documents state them", "Confirmed by you" and "Proposed, waiting for your yes", each with its grounds, "Correct…" and "Reject"; "Related": the documents its names and relations rest on and the tasks that proposed them; and "Merge with…" an entity of its kind, confirmed natively.
- **"Related"** on a document's page gains "The organization's relations resting on it", and on a task's page "Relations it proposed", each as it stands now, within the same bounds (50, nothing secret). A task's page also names the "Documents its model said state no relation", each "(not verified)" (M9 T9.12).
- Fast tests: `src/knowledgeReview.test.tsx`, `src/knowledge.test.tsx`. Window test: `t87_proposals_are_confirmed_in_batches_in_the_window`.

As built (M6 T6.8, `Plans.tsx`, `Memory.tsx`): a plan step's note proposed as memory.
- **On the run's card:** the notes are numbered ("Note 1, from read"). The footer offers "Propose note N as memory" for each observation, never for a question or a blocker.
- **Proposing only proposes.** The page then says, from Core's answer, what became of the item and whether later tasks are told it: "Proposed as memory. Later tasks are told it only if you keep it in Library → Memory.", or that it is in memory, rejected, expired, or waiting for a look.
- **In Library → Memory:**
  - such a fact is "A note of step read, written by its model · not verified";
  - it comes from "note 2 of step read in a plan run; its words are that step's model's", and once you corrected it, from "your correction of note 2 of step read in a plan run, which that step's model wrote";
  - it offers "Open the task that wrote it";
  - keeping it is the same native confirmation.
- **Fast tests:** `src/plans.test.tsx`.

### 4.8 Permissions

Waiting for your answer; where documents may go (per class: only this computer, this computer and my network, also online models; Secret never); what each agent may do; standing permissions (M5 T5.17: each with what it lets run alone, its account by name, its fixed arguments, data class, until when and its uses, and "Revoke…"; one is made only from an approval's card, "Also allow the same action without asking" for 7, 30 or 90 days, or, for a public search that leaves this computer, "Also allow any question to this server without asking" (M5 T5.12), `security.md` §5.1); your answers; proof (check the record; export a verifiable record, M7).

### 4.9 Activity and Settings

Activity: every decision as recorded, filterable. Settings: appearance (like Windows, light, dark), notifications (pop up, quietly, off), engine (Core, worker, recovery, and in M7 backups, retention, updates and diagnostics).

As built (M7 T7.3): Settings → Engine has a Backups part. It says that Delego backs up every day and keeps the last 7, and that keys and tokens are never in a backup. "Back up now" makes one in the data folder. "Back up to…" asks for a folder in the Windows folder dialog, and the window says, beside it, that a backup outside the data folder holds the documents and outputs in clear and is never removed by Delego. A table lists each backup: when it was made and why, where (the data folder or a folder the person chose, with the backup folder's own name), its size and file count, and whether it verified when last checked, with what differed if it did not. "Verify" checks one again. A daily backup that failed is said in an alert, with its reason, until one succeeds.

As built (M7 T7.12): Settings → Notifications.
- **When something waits for you**: "Pop up" (the default), "Quietly: the tray icon's count only", or "Off". Beside it, what a notification says: Delego's own words and names you gave, never text a model wrote, and that clicking one opens the window at the item (from the pop-up; from the notification centre the tray icon opens Delego, M7 T7.15).
- **"Keep Delego in the tray when this window is closed"**, on by default. Beside it, what "Quit" in the tray icon's menu does: it closes the window and the icon; the engine finishes its work, and routines still run.
- **"Start Delego in the tray when Windows starts, so routines run after a restart"**, off by default. When Windows refuses the change, an alert says so and the other settings are kept. When Windows started Delego on another data folder until then, the window says that from now on it starts Delego on this one.
- **"In the tray now: …"**: the tray icon's text as it is now, so the count can be checked without opening the tray.
- An alert when Windows refused the last notification.
- **The tray icon**: its tooltip is the count ("Delego: 2 items wait for you"); its menu has "Open Delego" and "Quit"; a click opens the window.
- **A notification** has a title ("An approval waits for you", "A question waits for you", "A plan waits for you") and one or two sentences, for example: "A task asks for your approval before it acts. It would act through your account “w2-test”. Open Delego to see exactly what it would do." Clicking it opens Permissions, the task's page or Workflows, when it is clicked as a pop-up. A click in the Windows notification centre removes it and opens nothing, since Delego has no COM activator (idea I-16); there the tray icon opens Delego. With Windows' Do not disturb on, no pop-up shows, only the notification centre.

As built (M7 T7.11): Settings → Engine has a Diagnostics part, for whoever helps when something goes wrong.
- **What it says.** It says that the file holds what the part shows and the warnings and errors of the last 7 days by kind, and never a log line, key, token, document, task content or folder path.
- **The facts.**
  - Engine: version, running since when.
  - Worker: running since when and its version, or not connected; how many times it was started, when more than once.
  - Database: its schema version and size, and the last "Check the database". Problems found are said in an alert, with what to do: restore the newest backup that verifies, or keep the diagnostics file for whoever helps.
  - Stored files: all found when the engine started, or how many are missing or changed.
  - Backups: how many, the newest one's time, why it was made and whether it verifies; when the last daily one failed.
  - Retention: the rule and the last check.
  - Logs: files, size, and how many warnings and errors of how many kinds.
  - A part the engine could not read says so.
- **The kinds.** A table of the 10 most frequent kinds of warnings and errors of the last 7 days: what (Delego's message, or the library it came from), where (engine, worker, command line), how many, and the last time.
- **Three buttons.**
  - "Check the database": it reads the whole database; work goes on meanwhile.
  - "Save diagnostics…": the Windows save dialog; the window then says the file's own name, or that nothing was saved.
  - "Refresh".
- **When it is read.** When the part opens and on "Refresh", not every few seconds: reading the logs takes its time.

As built (M7 T7.9): Settings → Engine has a Retention part.
- **The rule.** Four choices: delete a task's content 30 days, 90 days, a year after it ends, or never. Choosing one sets it at once, with no confirmation: it widens nothing.
- **What goes and what stays**, said beside the rule:
  - a task's content is what its model answered, what its tools returned, its questions and your answers, and a plan run's notes;
  - the task stays, with its history, its summary and its outputs, and what Delego did outside your computer;
  - documents and the facts you kept stay.
- **Backups**, said honestly: a backup made before the content was deleted still holds it until that backup is replaced, and so does any copy of a backup saved elsewhere.
- **Logs** are deleted 30 days after their day.
- **The last check**: when it ran, what it deleted, and how many tasks it could not delete now (tried again at the next check).
- **Pages after a deletion.**
  - A task's conversation says, in the place of its messages, that its content was deleted, when, and under which rule.
  - A plan run says its notes were deleted.
  - A fact kept from a deleted note says the note itself was deleted.

As built (M7 T7.4):
- **First start.** On a data folder with no workspace, the window starts on Welcome and no engine runs yet. It offers two things:
  - "Start a new workspace".
  - "Restore from a backup…": asks for a backup's folder in the Windows folder dialog. The note beside it says that every file is checked before anything is copied, that the backup goes only into this empty folder, that the work goes on as after a restart, and that keys and tokens are entered again afterwards.

  Once a backup is restored, the window says when it was made, its files, its size and the histories checked. A refusal is said in words; closing the dialog restores nothing.
- **Settings → Keys and tokens.** Every provider's key and every account's token, by name, in one place. For each: its credential's name, and whether it is stored on this computer (stored, missing, unreadable). "Enter the key…" or "Enter the token…" opens the shell's Windows prompt, and the result says how many waiting tasks went on. Entering a provider's key resumes its runs, as an account's token does (Silviu, 8 Dec 2026).
- **Needs you.** While any key or token is missing, Home shows "Keys and tokens missing", with a way to Settings. A task waiting for a missing or refused key says so on its page.
- **Engine not connected** (M7 T7.5). When the engine the window starts stops before it answers, the window says why at once: the reason the engine gave (a backup before a migration that failed, for example because the disk is full; a migration that failed, with the backup it kept; a database a newer Delego migrated, with the backup to restore to go back), with "Try again".
- **Run page.** A run that went on in a new segment after a restore says so in words: the provider's own state of the calls before it cannot be opened on this computer, the run went on with what any model can read, and nothing failed. The event list describes `model.segment_started` the same way.

As built (M7 T7.8):
- **Settings → Engine → Updates.** It says which version of Delego runs, and how the last update ended: installed, not installed, not started, or not known in a workspace restored from a backup made during it, with the reason; not installed and not started in an alert. "Install an update from a file…" asks for a `.delego-package` file in the Windows open dialog. The note beside it says that only a package signed with Delego's key and newer than this version is installed, that a backup is made first, and that work in progress pauses and continues after. A package Delego refuses is said with Core's reason. Closing the dialog installs nothing.
- **The native confirmation** says what Delego read in the package's signed manifest, never the file's name: the running version and the new one, the key, the installer's size and SHA-256, and what happens. Once confirmed, the window says that Delego closes and starts again by itself once installed, and the window closes.
- **An approval whose tool changed** (after an update, say) says, on its card, why it needs a new approval, from Core's record, and offers only Deny.

### 4.10 Native confirmation

Drawn by the shell from Core's record, outside the WebView (ADR-012): the exact action, destination, account, payload with its hash, why Delego asks, the fingerprint and its expiry. Buttons: the action ("Send to …") and "Not now" (default). The action's button stays disabled until the person ticks "I have checked this action and its destination", and for a second after; unticking disables it again (`ideas.md` I-9, M4 T4.1), so keys typed by chance, Tab then Enter included, cannot approve. Saying no is possible from the app; saying yes never is. An approval that also makes a standing permission (M5 T5.17) says so in the confirmation: the permission in words, its days on the action's button ("Write to …, allow 30 days") and in the box to tick.

## 5. Tools for agents

A tool is what lets an agent do something: search, read, write, send. Every external effect goes through the Tool Dispatcher after a policy decision (`architecture.md` §5), so the app shows tools as governed objects, not as plugins an agent picks up.

### 5.1 Kinds of tools

| Kind | Examples | When |
| --- | --- | --- |
| Built-in | `workspace.search`, `source.read`, `inbox.read`, `artifact.write`; `artifact.read` (M6 T6.2), `note.post` (M6 T6.3), the coordinator's `plan.rework`, `plan.mark`, `plan.stop`, `plan.next` (M6 T6.4), `plan.add_item` (M6 T6.6) and `plan.propose_change` (M6 T6.7) | Now (M2) |
| Connector tools, acting on an account | publish or send one exact artifact version | M4 (W2) |
| MCP tools, from a tool server | whatever a reviewed server exposes | M5 (§5.6) |
| Sandboxed code | running code in an isolated sandbox | M7+ only; no host code execution in the pilot (ADR-018) |

### 5.2 What the app shows for every tool

What it does in plain words, and what the model is told it does (its description, exactly as sent; M5 T5.18); its effect (reads only, writes inside Delego, acts outside Delego); whether it sends data off the machine; its origin (built-in, connector, MCP server) and version; its argument schema by digest; its review status and health; which skills request it and which agents can use it; its recent use from the ledger (calls, allowed, asked, refused).

### 5.3 How an agent gets tools

1. A **skill** requests tools by name. A skill requests authority, it never grants it (`architecture.md` §7).
2. The **agent** may narrow that list (never widen it): in Agent Studio, the Tools step lists the skill's tools with a switch to turn one off for this agent. A tool the skill does not name is not offered.
3. The **person's rules** narrow again: workspace data rules, standing permissions, connection scopes (`security.md` §4).
4. Every **call** is decided by policy at the dispatcher, and the task shows the decision in plain words.

To give an agent a new capability, the person chooses or imports a skill that requests the tool. From M5, a skill can be written in Agent Studio; it becomes a skill version like an imported one: pinned by digest, reviewed, tested, then enabled. Tools never come from model output or skill text alone.

### 5.4 Where tools appear

- **Connections → Tools:** the catalogue, filterable by kind and effect; each tool has a page (§5.2) and can be disabled, which Core enforces for every skill and agent. As built (M5 T5.13): each row's last column, "In use", has "Disable" (no confirmation: no task calls it from then on, also in a task already running) or, for a disabled tool, "Disabled: no call runs" and "Enable…", which opens the native confirmation "Let agents use … again?" ("Use it again") with the tool as Core lists it: what it may do, whether the request leaves, what the model is told and the skills that request it. A refused call shows "you disabled this tool in the catalogue" on its task page. Window test: `t513_a_tool_is_disabled_and_enabled_again_in_the_catalogue`.
- **Agent page → Tools:** the tools this agent may use, with the effect of each and how often it was allowed, asked about or refused.
- **Agent Studio → Tools:** the narrowing switches and the authority they produce.
- **Task page:** each step names its tool and why it was allowed.
- **Skill review:** the tools a skill requests and the limit they produce, before it is enabled.

### 5.5 Adding tools

Built-in tools come with Delego. Connector tools arrive when the person connects an account (M4). MCP tools arrive with a tool server (§5.6). In every case a tool whose effect is not yet reviewed is treated as "acts outside Delego" until the person reviews it.

### 5.6 MCP servers

MCP is a connector mechanism, not an authority system (ADR-014, `security.md` §10). Recommendation for how it appears in the app:

1. **Where:** Connections → **Tool servers**. Each server is a connection with a Delego-assigned identity, its endpoint or package digest, protocol version, account, health, the tools it exposes with their schemas by digest, and a revoke button. The server's self-reported name is shown as a label, not as its identity.
2. **Adding one is a person's action** in the app, never a model's. Remote servers sign in through the OAuth flow of ADR-022 where needed; each server gets only its own scoped credential.
3. **Every tool is reviewed before use.** The review shows what the tool says it does (untrusted text), its arguments, and asks the person to confirm what it does in Delego's terms: reads only, writes inside Delego, acts outside Delego, and whether it sends data off the machine. The server's annotations (`readOnlyHint`, `destructiveHint` and others) are shown as hints, never applied as authority.
4. **A changed tool list or schema is blocked until reviewed again** ("changes waiting for review" on the server and in Needs you).
5. **Agents get MCP tools only through skills.** A skill names the tools it requests; an agent's envelope and the person's rules can only narrow them (`security.md` §4). In Agent Studio, MCP tools appear under the skill's tools, never as a free list to attach.
6. **Order:** remote servers first (M5, through `delego-mcp` and the egress rules of `security.md` §11). **Local servers** run as the user and stay disabled in the app until ADR-028 decides their containment; until then the Tool servers screen says so plainly instead of offering them.
7. **Output and metadata are untrusted:** shown with the "not verified" voice, quoted in model context, never obeyed, and they taint the run (`security.md` §3).
8. **Delego as a gate for other MCP clients** (`ideas.md` I-1) is a separate decision. If accepted, it would appear under Connections → "Clients using Delego", with every call going through the same policy, approvals and record.
9. **As built (M5 T5.12).** Connections → Tool servers (`ToolServers.tsx`): each server's card (address, where it runs, its own name as "its own words, not verified", protocol, added, last checked, "Check again", "Remove…"); each tool as a section with its status in words ("Not reviewed: agents cannot use it", "Approved", "Changed since your review: blocked until you look again", "No longer listed by the server"), what the server says it does (not verified; a long text cut at 240 characters with "Show all of it", found live), its id for skills, its arguments and the server's hints "not applied"; "Review…" opens the class as radio buttons (R3 until the person chooses), "Off this computer: yes, every call sends its arguments to …", and "What the model is told", required when the server's text is too long or empty; "Approve…" completes only in the native confirmation, "Refuse the tool" needs none. A tool changed since its review is a card in the Control room's Needs you ("Open Tool servers"). Local servers are named as not available yet (ADR-028). A tool's row is a section, not a list item: in a list item the WebView does not expose inline text, such as the status, to UI Automation. Window tests: `t512_a_tool_server_is_added_its_tool_reviewed_and_removed_in_the_window` (a name refused before any confirmation, "Not now", approval, a change, Needs you, removal) and `t512_any_question_to_a_server_is_allowed_from_a_public_searchs_approval_card`.

## 6. Visual language

- **Windows-native:** the system font (Segoe UI Variable), 8-point spacing, 10–14 px corner radii, depth only for overlays, light and dark themes following Windows.
- **Colour:** spruce green (`#1d5c54` light, `#74c0b1` dark) for brand and primary actions; amber only for authority (questions, approvals, Needs you); red only for stops; status always with a text label, never colour alone.
- **Agents:** a role icon on a muted hue (teal, indigo, plum, slate); never amber or red, which are reserved.
- **Voices:** Delego cards have a tinted surface, a shield and the word "Delego"; agent text carries the agent icon and "written by the model"; untrusted text has a dashed amber edge and "not verified".
- **Icons:** Lucide (ISC licence, no dependencies); it needs its `dependencies.md` entry when the app adopts it.
- **Motion:** only a "working" pulse; reduced motion respected. Keyboard reaches everything; focus is visible.

## 7. Rules the interface must keep

- The WebView never decides policy, authority, approvals, run state or durable state (ADR-008). It displays Core's answers and sends commands.
- Only Core-drawn cards carry actions that change state; model or document text never contains working controls.
- Every "planned" or "preview" feature is labelled with its milestone; nothing simulated is presented as real.
- No step counts that the engine cannot know; show steps so far, phase, time and limits used.
- No silent model switch, no automatic grant, no blind retry; an unclear outcome is shown as unclear with a reconcile action.
- No secrets, raw paths or sealed provider state in the WebView (`security.md` §7).

## 8. Truth sources for each element

| Element | Source in Delego | Status |
| --- | --- | --- |
| Brief verdict (data rules, may / asks / never) | `task.brief`: Core resolves the task as `task.submit` would and asks the data policy and the policy decision, creating nothing | Exists (T3.6b) |
| Agent authority | Derived by Core from the skill's tools, workspace rules, grants and agent envelope | Skill envelope exists (T2.16); agent envelope M5 |
| Tool catalogue and tool pages | Tool descriptors (class, egress, schema) and the ledger's `operation.proposed` events and policy decisions | `tool.list` (T3.7): catalogue with usage counts; disabling a tool (`tool.disable`, `tool.enable`) since M5 T5.13 |
| Steps and reasons | Run events (`operation.proposed`, policy decisions), rendered in plain words | Exists (T3.3, T3.6) |
| Evidence line | `run check` result and the report's citations | Exists (T2.15, T3.6) |
| Tasks of one conversation or hand-over | A link between tasks (`follows`, `follow_ups`) | Follow-up exists (T3.6b); hand-over M4 |
| An agent's question and the person's answer | `run.waiting` with reason `USER_INPUT` and the question; `run.answer` records `run.input_provided` | Exists (M1 Core, T3.6b command) |
| Control room list | `run.list` with phase, last event and its time, steps so far, limits, skill, follow-up link | Exists (T3.6b) |
| Watchlist | `watchlist.get` / `watchlist.set`, a display preference stored by Core | Exists (T3.6b) |
| Agents | App presets in M3; agent definitions in M5 | M3 preset; M5 Core |

## 9. Changes this direction needs

Each is its own task or ADR, proposed for Silviu's decision:

| Change | Where | When |
| --- | --- | --- |
| ADR-032: Command Center structure (this document replaces "fixed responsive layout first; no widget editor in the pilot") | `decisions.md`, `architecture.md` §16 | Before the M3 UX task |
| UX foundation: tokens, shell, navigation, the four voices, row/card/page/peek components | `apps/desktop` | M3, before T3.7 |
| Control room, Work, task page on real Core data (rework of the T3.6 screens) | `apps/desktop` | M3 |
| Brief check without starting a task | protocol, Core, shell command list, Q8 tests | M3 |
| `RunSummary` with phase and last activity | protocol, Core | M3 |
| Link between tasks (follow-up, hand-over) | schema, protocol | M3 (follow-up) / M4 (hand-over) |
| Conversation on the task page and Talk to {agent} (§4.3a) | `apps/desktop`, on the link between tasks | M3 (T3.6b) |
| `run.answer`: the person answers an agent's question (Core's `provide_input`); which runs may ask (`ask_user` in the pinned configuration) | protocol, shell command list, Core, Q8 and e2e tests with a scripted model that asks | M3 (T3.6b) |
| Notes to a working agent, included in its next model call and its context manifest | runtime, ledger, design note or ADR | Later (decide) |
| Watchlist storage | shell or Core preference | M3 |
| Native confirmation buttons name the action; stray typing cannot approve (`ideas.md` I-9: a box to tick, and the action's button enabled only a second after it, so Tab then Enter reaches only "Not now") | `delego-client` shell, `delego-win` dialog, T3.4 tests and T4.1's window test | M4 (T4.1, done 13 Nov 2026) |
| Windows notifications and a tray icon | shell, `delego-win` | M7 (Silviu, 7 Dec 2026; M7 T7.12): a tray icon with the count of what waits, and a notification for an approval, a question or a plan step waiting, in Delego's own words and never a model's. Done (M7 T7.12, 10 Dec 2026) |
| Tool catalogue query: descriptors, which skills request each tool, usage counts from the ledger; disabling a tool | protocol, Core, policy | M3 (catalogue, read-only) / M5 (disable, MCP) |
| Agent definitions in Core, with their narrowed tool list; Agent Studio stores them | domain, schema, protocol | M5 |
| Workflow definitions and schedule triggers | domain, ADR | M5 |
| Tool servers (MCP), remote first | `delego-mcp`, Connections | M5; local after ADR-028 |

## 10. Order in M3 (proposal)

1. ADR-032 decided.
2. UX foundation (tokens, shell, components, keyboard, themes), with the visual tests of Q12 kept green.
3. Control room, Work and the task page on real Core data, with the brief check and `RunSummary` changes.
4. T3.7 in the new structure: Agents → Skills, Connections → Models and Tools (read-only catalogue), Library, and the agent's Tools tab.
5. T3.8 (key entry), T3.9 (W1 from the UI), T3.10 (gates and walkthrough).
