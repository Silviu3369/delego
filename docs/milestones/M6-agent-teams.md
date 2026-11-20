# M6 — Agent teams

Status: **planned, draft task list** (Silviu, 21 Nov 2026). It becomes the current milestone when M5's gate passes; its task list is then written in full, using what M5 taught us. Until then nothing here is built.

Daily-use hardening, numbered M6 until 21 Nov 2026, is now M7 with the same content (`architecture.md` §21).

## Goal

Agents work together on one piece of work, each knowing what the others did, without overlapping, with a memory they share and a coordinator that checks the work and gives directions, while authority stays exactly where it is today. The design is `ideas.md` I-14, which joins I-12 (plans Core runs) and I-13 (the shared state of the work), with its sources in `sources.md` and its check against the vendors' own guidance (21 Nov 2026).

In short:
- **Core is the conductor:** a plan the person approves; Core starts each step, enforces it and records it. No model decides at run time what runs.
- **A coordinator agent is the team lead:** it checks each step's work and gives directions only as moves from a closed list that Core validates. It never approves an action, adds a tool or changes the plan by itself.
- **No overlap, by code:** each step owns the outputs it declares; Core assigns each step once; steps that act outside Delego never run at the same time.
- **Communication without a channel for instructions:** outputs as exact versions, typed notes shown only as data, questions to the person, plan changes the person approves.
- **Shared memory in four tiers:** the work board (Core writes it), the outputs, the notes, and curated memory (kept only on the person's yes), each filtered by data class.

## Built on M5

T5.19 (a worker that drives several runs: parallel steps), T5.9 (workflow definitions and the scheduler that creates ordinary tasks: a plan grows from it), T5.7 (curated memory), T5.3 (agents), T5.17 (grants), M4's hand-over of exact artifact versions.

## Tasks (draft, in order)

- **T6.0 — Decisions and an ADR.** The plan as a runtime primitive; the coordinator's closed list of moves; whether approving a plan needs the native confirmation; the most steps that may run at once (recommendation: 3); whether notes outlive their plan; F8 (fast tests for the frontend, from the external audit), since this milestone adds the Workflows screen.
- **T6.1 — Plans in Core.** Plans, versions and plan runs; steps with their brief, inputs, dependencies and owned outputs; events on a plan stream; the executor for steps one after another; limits across the plan. Recovery tests: a crash between steps creates each step's task once, and a plan resumes.
- **T6.2 — Owned outputs.** A step's owned outputs pinned in its run; the dispatcher refuses a write outside them; a plan with two concurrent steps owning one output is refused. An `artifact.read` tool (R1, inside the run's workspace and data class).
- **T6.3 — The work board and notes.** A board slot in each step's context, written by Core from the record and listed in the manifest; `note.post` (R2) for typed notes shown to other steps as data; data-class filtering. A hostile note changes no authority, starts no step and appears only as data.
- **T6.4 — The coordinator agent.** A first-party coordination skill and agent; its moves as tools (rework with findings, mark a finding, ask the person, propose a plan change, recommend stopping, choose the next ready step, add a fan-out item within its limit). Tests on a scripted model: a move outside the list or the plan's bounds is refused; a hostile output telling it to approve something gains nothing.
- **T6.5 — Plans from the window.** The Workflows place (`ux.md` §4.5): a plan, its steps, the board and notes; approving a plan; a step's run page linked. A window test.
- **T6.6 — Fan-out and merge.** The same brief over each item of a list, at most N runs in parallel, then a merge step; only for steps with tools up to R2.
- **T6.7 — Plans proposed by an agent.** A planning skill proposes a plan from the goal before any untrusted data is read; steps propose plan changes; the person approves each.
- **T6.8 — Notes proposed as memory.** A note can become a curated memory candidate; it is kept only on the person's yes (T5.7's rules).
- **T6.9 — W4, the gate's workload.** Several agents on separate documents, checked by the coordinator, merged into one report, then published through W2: first on scripted models, then once live (small: two or three short documents), within the DeepSeek credit.

## Exit gate (draft)

- W4 runs end to end, scripted and once live, with its evidence recorded.
- The ownership, hostile-note, coordinator-move and plan-recovery tests pass; the recovery suite passes 20 consecutive runs with a plan in flight.
- Nothing about authority changed: the policy tests and Q4 to Q6 still pass, and every step's actions were decided as before.
- Silviu tries a plan from the window, and `docs/review/M6-agent-teams.md` is written.
