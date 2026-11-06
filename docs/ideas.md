# Delego — Ideas (not accepted)

Version: 0.3.1 · 1 November 2026

Proposals that are **not** part of the architecture. Nothing here is implemented unless it is moved into an ADR or a milestone task. Each idea names the trigger that should make us decide it.

**An idea taken from another product** (ADR-031) also says, in a few lines each: **Seen in** (what it does for the user, with dated public sources in `sources.md`); **Requirements** (the behaviour Delego needs, written so a test can check it); **Translation** (against the product contract §1.1, the non-goals §1.3, the security model and ADR-027: taken, reshaped or rejected, and why); **Already in Delego** (the parts it reuses); **Cheapest way** (a skill, a tool, a connector or a runtime primitive; the last needs an ADR); **Tested by** (tests, skill evals with negative cases, or a reference workload). Product names stay in the documentation, never in code, skills or prompts. Ideas accepted in v0.3.1 (fixture recorder, event hash chain, run bundle) have moved into the milestones.

| # | Idea | Decide when |
| --- | --- | --- |
| I-1 | Delego Gate: MCP proxy for existing agents | M1 gate passed |
| I-2 | Plan approvals (first use of ADR-031) | Approval UX design in M3 |
| I-3 | Per-value provenance (CaMeL-style planner/quarantine split) | W3 design in M5 |
| I-4 | Model report card from real runs ("can this run locally?") | M2 qualification suite works |
| I-5 | Deterministic external naming and draft-first connectors | First connector choice in M4 |
| I-6 | Sans-IO run engine with deterministic simulation | Start of T1.8 |
| I-7 | Mutation testing gate for security-critical crates | End of T1.3 |
| I-8 | Positioning: EU / Benelux professionals | Before any public release (ADR-025) |

---

## I-1 — Delego Gate

A local MCP proxy, reached over stdio (no TCP port, consistent with ADR-001), that existing MCP clients (any desktop assistant, coding agent or IDE that speaks MCP) use as their server. Every tool call passes through Delego's policy, digest-bound approvals, ledger and receipts before reaching the real tool or MCP server.

- **Why.** Reuses almost all of M1 and gives real daily use months before the M3 UI. It also shows that Delego's value is the control layer, independent of which agent or model sits on top (ADR-027).
- **Constraint.** Delego does not see or build the client's model context, so every call is treated as tainted (refinement 1 in `security.md` §3); only fixed-destination grants or fresh approvals allow R3.
- **Cost.** A stdio MCP server surface, mapping MCP tool calls to `ActionRequest`s, and approval UX outside the client (native confirmation).

## I-2 — Plan approvals

First use of ADR-031 (capability intake), when the M3 task list is written: agentic coding assistants show a plan and act once it is approved.

Approve a list of N exact actions (N digests shown individually) in one decision, instead of N interruptions. Each digest is still consumed once. Pair with plain-language policy reasons ("needs approval because the run read a web page and this sends data to a new destination") and a preview or diff for every R3 tool.

## I-3 — Per-value provenance

Run-level taint makes almost every real run tainted, so almost every R3 action needs approval. A CaMeL-style design (Google DeepMind, 2025) splits the work. A privileged planner model never sees untrusted data and writes the control flow. A quarantined model processes untrusted data and returns values, never calls tools. Each value then carries its provenance, and policy can say "the destination came from the user's task" instead of "the run is tainted". This fits Delego's code-controlled workflows. It needs research and a W3-sized workload to prove it.

## I-4 — Model report card from real runs

Shadow runs: the same task (new run, same pinned inputs, no side effects) on another model, compared automatically against the acceptance criteria. Qualification then comes from the user's own work, not only synthetic checks, and Delego can say "W1 passes 28/30 on local model X; this workspace could run locally". This makes "any model" concrete and measurable.

## I-5 — Deterministic external naming and draft-first connectors

- Derive the external resource name from the operation id. Reconciliation then becomes a lookup: a file created at a path derived from the operation id in a private repository (a second create fails, a read confirms), or an email with a `Message-ID` derived from the operation id, reconciled by searching the sent folder.
- Draft-first connectors: Delego prepares a draft in the target application and the user presses send there. This gives value without R3 in the pilot.

## I-6 — Sans-IO run engine with deterministic simulation

Write the run engine like the policy crate: a pure state machine `(state, event) → (state, commands)` with all I/O at the edges. Then a seeded simulator can explore thousands of event orders and crash points instead of the six fixed kill points of Q1, and replay any failure from its seed.

## I-7 — Mutation testing gate

Run `cargo-mutants` on `delego-policy`, `delego-ledger` and canonicalisation. Gate: no surviving mutants in `delego-policy`. Branch coverage (T1.3) shows that lines run, not that the tests would notice a wrong result. Mutation testing does, whoever wrote the code.

## I-8 — Positioning: EU / Benelux professionals

Accountants, lawyers and consultants who must keep client data confidential. Local models, enforceable data residency and an exportable, verifiable run record (Q21) answer "did confidential data leave this PC, and can you prove it?". Check any legal claim (GDPR, AI Act) with a qualified source before using it in marketing.
