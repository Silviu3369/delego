# How Delego was built

A guide for Pieter, written on 29 November 2026 at Silviu's request, so he can see how Delego came together and take whatever is useful for his own work: the architecture, the way of working with AI coding assistants, how it started, what you need to do the same, and the ideas that are still open.

This file explains and points; it decides nothing. The canonical documents stay where they are (section 11 lists them), and when this guide and one of them disagree, the canonical one is right.

**Which branch to read.** Pushes to `main` on GitHub pause when the month's free CI allowance runs out, so `origin/main` can lag behind. On 29 November 2026:
- `main` on GitHub stops at 15 November (M5's task T5.4);
- `wip` holds `main` as it really is (M5 complete, 27 November);
- `m6` holds the current milestone's work (M6, agent teams);
- this branch, `guide/how-delego-was-built`, is `wip` plus this file.

---

## 1. What Delego is, in one page

Delego is a local-first Windows desktop application in which AI agents do work under the authority the person grants, with any model the person chooses, hosted or local. The product is **the control**, not the model:

- **Authority:** every action outside Delego is decided by code (a policy), approved by the person for its exact form, or covered by a narrow standing permission the person made.
- **Durable execution:** a crash, a restart or a lost answer never repeats an effect or loses the record.
- **Recovery:** an outcome that cannot be known is marked `UNKNOWN` and reconciled, never retried blindly.
- **Provenance:** every model call has a manifest of exactly what it was given; every output cites what it rests on; every event is hash-chained.
- **Inspectability:** the person can see what each agent did, why it was allowed, and where each piece of data went.

The design rule, from `architecture.md` §4:

```text
Models propose.
Policy authorises.
Workers execute.
The ledger records.
Code verifies.
```

The product contract (§1.1) has eight promises, for example "every consequential action has a durable operation record" and "no model response alone can create authority or declare a consequential operation complete". The non-goals (§1.3) matter as much: no multi-user, no cloud hosting, no unrestricted shell or browser, no execution of model-written code, no automatic permanent memory, no plugin marketplace, no automatic model routing.

What protects what (`security.md` §1, ADR-024): Delego protects against hostile content (documents, web pages, tool output), a compromised user interface, other Windows users and network attackers. It does **not** claim to protect against malware running as the same Windows user, administrators or kernel compromise, because Windows cannot separate processes of the same user. Tests never claim more than this.

---

## 2. How it started

| Date | Step |
| --- | --- |
| before 31 Oct 2026 | Two briefs ("Project X" and a helpdesk use case) and an arc42-style architecture draft, first called "Project X", then "Achates". The draft was reviewed by two different AI coding tools (Codex and Claude), and their reviews fed version 0.2 of the specification. |
| 31 Oct 2026 | Architecture specification v0.3. Rust chosen as the core language (ADR-005). The name Delego (Latin, "I delegate") chosen over Achates (ADR-026). |
| 1 Nov 2026 | v0.3.1, the canonical baseline: vendor independence made a rule (ADR-027), one tool-neutral instruction file for every AI assistant (`AGENTS.md`), approvals confirmed outside the web view (ADR-012), the event hash chain, the data residency rules. Then milestones **M0** (foundations) and **M1** (durable core) were built and passed their gates the same day: 38 commits. |
| 2–13 Nov | **M2** (model gateway, first workload W1 on two different provider protocol families) and **M3** (the desktop app). Both gates passed on 13 Nov. |
| 13–14 Nov | **M4**, the first real side effect: a report published to a disposable private repository, approved in a native window, executed once or reconciled. Gate passed on 14 Nov on Windows CI. |
| 14–27 Nov | **M5** (generality): a second kind of workload (tables), curated memory, routines, an MCP client, skills written in the app. An external audit by a second AI model on 15 Nov; its main findings became tasks T5.15 to T5.19. All tasks done; the gate waits only for the Windows CI run of 1 Dec. |
| 27 Nov → | **M6** (agent teams) on its own branch: plans that Core runs, a coordinator agent with a closed list of moves, owned outputs, a work board. Security-critical changes reviewed by independent AI reviewers. |

The order mattered. The specification, the security model and the decisions came **before** any code, and the first code was the part nobody sees: the ledger, the policy, the state machines and the tests that prove recovery. The user interface came only in M3, and the first real write to the outside world only in M4, once approvals, recovery and reconciliation were already proven against fakes.

In numbers, on `m6` at 28 November: about 160 commits; 19 crates; about 100,000 lines of Rust (roughly half of them tests), about 8,000 lines of TypeScript; about 890 Rust tests plus fast frontend tests; 23 database migrations; 34 ADRs; 24 quality gates.

---

## 3. The way of working

This is the part most worth copying. Most of the code was written by AI coding assistants; the person owns the decisions. The method exists so that code is never trusted because it compiles or because the assistant says it works.

### 3.1 Documents first, and each has one job

| Document | Its one job |
| --- | --- |
| `docs/architecture.md` | What Delego is and why. Canonical. |
| `docs/security.md` | The threat model and the rules that follow from it. |
| `docs/decisions.md` | Accepted decisions (ADRs), each with its problem, decision, consequences and dated history. Code that contradicts an accepted ADR is a bug in one of them, resolved before merging. |
| `docs/quality-gates.md` | The tests that decide when a milestone is done (Q1 to Q24). |
| `docs/milestones/Mx-*.md` | The work list: tasks in order, each with "done when", and a dated status written when it is done. |
| `docs/ideas.md` | Proposals that are **not** accepted. Nothing in it is built unless a milestone task says so. |
| `docs/sources.md` | Every external fact used (crate APIs, provider behaviour, specifications), with the date it was checked. |
| `docs/dependencies.md` | Every dependency, with purpose, licence, security relevance and update policy, before it is added. |
| `docs/review/*.md` | Plain-language walkthroughs of each milestone for the owner, and the audits. |
| `AGENTS.md` | The only instructions for AI assistants (section 3.2). |

Only the current and the next milestone have detailed task lists. Later ones are planned when the earlier gate passes, using what was learned.

### 3.2 One instruction file for every AI tool

`AGENTS.md` holds everything an assistant must know: what to read first, the current milestone, how to work, the rules that must never be broken, when to stop and ask, and the exact commands. `CLAUDE.md` is a one-line pointer to it; other tools read it directly. Nothing in the project requires a particular AI tool (ADR-027): rules are checked by tests and CI, never by one tool's hooks.

Some of its rules, to show the tone:
- Work only on tasks of the current milestone, in order. If something outside it seems necessary, say so and ask.
- For any invariant (a state transition, a policy rule, a recovery rule), write the test first, then the code.
- Never weaken, skip, ignore or delete a test to make a build pass.
- Never invent an API, a CLI flag or a provider field: check the official documentation or a recorded fixture, and say so when something cannot be verified.
- Stop and ask the owner when a task would change an accepted ADR, when a security rule seems to block it, when documentation and observed behaviour disagree, when a test is flaky, or when unsure. "Asking is cheaper than rework."

### 3.3 Who decides what

- **The person (Silviu) decides:** every ADR, every policy rule, every choice a task leaves open, every dependency with an unusual licence. Assistants present options with a recommendation; the decision is recorded with its date ("Silviu decided, 21 Nov 2026, each as recommended").
- **Only the person does:** storing API keys and tokens (in a Windows console or credential prompt no assistant can read), approving a live write, keeping a memory item, enabling a routine, trying each new screen.
- **The assistants do:** re-verifying sources, writing tests and code, running every check, writing the documentation and the walkthroughs, and reporting failures plainly.

Steps only a person can do are planned at the start of a milestone and kept few. Anything that takes days (a free model quota, creating a repository and a token) starts first.

### 3.4 The loop for one task

1. **Re-verify** the facts the task depends on from official sources, with dates, into `sources.md` (for example, at M5's start: the MCP specification, the `rmcp` crate, the time-zone rules).
2. **Decide** what the task leaves open, with the person.
3. **Tests first** for every invariant, each seen failing before the fix.
4. **Code,** keeping security-critical crates small and explicit: small functions, explicit types, no clever generics or macros, a comment stating each invariant.
5. **Run every check:** `bash ci/check-all.sh` (format, lints, the frontend build, all tests, the development-feature tests, supply chain, gate protection, secret scan), stopping at the first failure. Report the actual output, not a summary.
6. **Commit** with the task id in the message ("T5.9: routines in Core, gate Q14").
7. **Update the docs in the same change** when behaviour or a decision changes, and write the task's dated status in its milestone file.
8. **Push** once per finished task. CI on a clean Windows runner is the second check, after the local one.

At a milestone's end: every gate test passes, the process-level suites pass 20 times in a row, a plain-language walkthrough is written in `docs/review/`, and the owner confirms he can follow it.

### 3.5 Rules enforced by checks, not by goodwill

If a rule can only be followed voluntarily, a check is proposed for it. Some of the checks:

- **The architecture test** (`tests/architecture/`) fails if a crate depends on one it may not (the dependency matrix of `architecture.md` §6), if an HTTP client appears outside the three network crates, if `unsafe` appears outside `delego-win`, if test-only code can reach a release build, or if a vendor's name appears in Rust source outside the model gateway (gate Q20).
- **Clippy** bans socket types and DNS lookups everywhere except the three network crates.
- **`cargo deny`** checks licences against an allow-list (exceptions are ADRs), bans every known model vendor SDK, and checks advisories; `cargo audit` runs too.
- **Gate protection:** a CI script fails if a gate test (`q01_…` to `q24_…`) disappears or gains `#[ignore]`.
- **A secret scan** runs over the recorded fixtures.
- **Q22** fails if workload words ("report", "table", "finding", …) appear in the core crates, so the core stays general.

### 3.6 Fakes first, then live early, on safe data

- Every external party has a fake: a scripted model, fake tools that count calls per idempotency key, a fake provider replaying recorded streams, a fake repository, a fake MCP server, all on loopback.
- Real provider streams were **recorded** before the gateway existed (a small fixture recorder, M0), so the M1 ledger was shaped by real behaviour, not guesses.
- Then each new capability runs **live early in its task**, not at the gate: "live runs find what fakes miss". Live runs use synthetic documents only, a disposable repository, a copy of the data folder, and the owner's own keys.
- **Failpoints** (compiled only in development builds) kill the worker at every boundary of the consequential-action protocol, so recovery is tested with real processes (gate Q1).
- **Window tests** drive the real desktop window through Windows UI Automation. They need the keyboard and mouse left alone, and they take turns on shared resources (the window, Credential Manager).

### 3.7 Independent reviews

- **External audit (15 Nov 2026).** A second AI model, with no part in the code, read the architecture and the security-critical crates, ran the checks and wrote findings with scenarios. Each real finding became a task: the lease kept during long calls (T5.15), widening changes confirmed natively (T5.16), standing permissions the person can see and revoke (T5.17), tools described to the model (T5.18), a worker that drives several runs (T5.19). See `docs/review/2026-11-15-external-audit.md`.
- **Security reviews (since 27 Nov 2026).** Every change to `delego-policy`, the dispatcher, `delego-ledger` or `delego-win` is reviewed by an agent that did not write it, started without the author's conversation, reading only (`docs/review/security-review.md` on `m6`). Each finding is verified against the code; a real one is fixed with a test that fails before the fix. Four such reviews in M6 found 21 issues, one of them critical (text crossing data classes), and each was fixed with its test. This is weaker than a human security expert, and a professional review is planned before any public release.

### 3.8 Lessons, from the milestones' "What Mx taught us" sections

- Environments differ: CI failures came from the runner, not the code. Identity checks compare canonical values; tests with a network use loopback only.
- Anything with real processes, sockets or windows is looped 20 times before a gate; flakes are investigated, never retried away.
- The stored formats (receipts, events) are contracts from day one: version them, so later changes are migrations.
- The approval subject *is* the approval screen: what the person sees is rendered from the exact record the digest covers, never from model text.
- Everything a person gives Delego (files, keys, approvals) goes through a native window of the shell, never through the web page.
- Entering a key was the hardest step for the user; a native credential prompt replaced the console.
- Windows Credential Manager can lose or undo changes made at the same time (measured: about one in 25,000 to 165,000), so every credential write is confirmed by reading back.
- Every model answer taints the run, so only a permission that fixes the destination, the account and the parameters lets a run act alone.
- Dates are taken from the clock, never typed: a wrong date had been written by hand into several documents.
- A test run must never touch the owner's real data: every test and every trial uses its own data folder.

---

## 4. The architecture

### 4.1 Processes

```text
Delego.exe (Tauri 2 shell + React/TypeScript in WebView2)
   │  no secrets, no file system, no shell, no network: it asks, it never decides
   │  small typed command surface; native windows for approvals, files and keys
   ▼
Windows named pipe (explicit DACL, current user only, remote clients rejected)
   ▼
delego-engine.exe --role core      registry, grants, approvals, scheduler, events, supervision
   │  SQLite (WAL) + content-addressed files = the single source of truth
   ▼
delego-engine.exe --role worker    run engine, context builder, model gateway, tool dispatcher
   ├── model providers (three wire-protocol families, hosted or local)
   └── tools, connectors, MCP servers (typed, schema-validated, through the dispatcher)

delego-engine.exe --role ctl       a command-line client with no more authority than the UI
```

Closing the window does not stop runs. Core runs the worker in a job object so it never outlives Core; leases with fencing tokens guard against a worker that is still finishing when its successor starts.

### 4.2 Crates and their rules

19 crates under `crates/`, each with a list of the workspace crates it may depend on, enforced by the architecture test:

| Crate | Role |
| --- | --- |
| `delego-domain` | ids, entities, statuses and their transition tables; no I/O |
| `delego-protocol` | pipe messages, framing, generated JSON Schemas |
| `delego-client` | the pipe client of `ctl`, the worker and the desktop, with the server check |
| `delego-policy` | the pure decision function: no I/O, no clock, no randomness, no model |
| `delego-storage` | SQLite access, migrations, path rules |
| `delego-ledger` | operations, attempts, approvals, receipts, leases, the event chain |
| `delego-runtime` | the run engine: steps, budgets, cancellation, completion checks |
| `delego-context` | the context of each model call, in slots with budgets, and its manifest |
| `delego-models` | the model gateway and its adapters; the only place vendor names appear |
| `delego-tools` | the dispatcher (the only path to any effect), built-in tools, connectors |
| `delego-mcp` | the MCP client, behind the dispatcher |
| `delego-skills` | skill import, validation, digests, checks by code |
| `delego-memory` | curated memory selection |
| `delego-retrieval` | full-text search with the scope inside the query |
| `delego-artifacts` | the content store: staging, hashing, promotion |
| `delego-secrets` | credential references, never values |
| `delego-win` | the **only** crate with `unsafe`: pipe security, process identity, DPAPI, Credential Manager, native dialogs |
| `delego-observability` | tracing with redaction, failpoints |
| `delego-testkit` | scripted model, fake tools; only ever a dev-dependency |

Network access exists only in `delego-models`, `delego-tools` and `delego-mcp`, all through one reviewed egress client (proxies disabled, the address checked at connect time, same-origin redirects only).

### 4.3 The consequential-action protocol (`architecture.md` §8.3)

The heart of Delego, in short:
1. The model proposes a structured tool call.
2. It is validated against the tool's pinned schema, and numbers outside the safe-integer range are refused.
3. The arguments are canonicalised (RFC 8785) and an **action digest** is computed: SHA-256 over one object naming the tool, its version, its schema digest, the account, the arguments and the hashes of every artifact the action uses.
4. The **intent** is committed (operation id, digest, status `PROPOSED`, its event) in one transaction.
5. The policy decides: Allow, RequireApproval or Deny, with its version.
6. If approval is needed, the run waits. The person sees exactly what the digest covers and approves in a **native Windows confirmation** outside the web view, with a box to tick and a delay so stray typing cannot approve (ADR-012).
7. Immediately before sending, the policy runs again (revocations, expiry, budgets).
8. The approval is **consumed in the same transaction** as the move to `DISPATCHING`: one approval, one digest, once.
9. The credential is resolved inside the dispatcher, never in model context; the request carries an idempotency key.
10. The receipt, or the error class, is committed. An ambiguous outcome becomes `UNKNOWN` and is reconciled by asking the target, never by sending again blindly.
11. The result goes back to the model as untrusted data, and the run is tainted.
12. Completion is checked by code: "done" from a model has no authority.

No database transaction is ever held open across a network call.

### 4.4 Other building blocks

- **Status tables.** Runs (QUEUED, ACTIVE, WAITING with a reason, SUCCEEDED, FAILED, CANCELLED, EXPIRED) and operations have explicit transition tables in `delego-domain`, tested over every pair.
- **The event record.** Every state change is committed with its event. Events are hash-chained per stream (tamper-evident, not tamper-proof), and the chain covers payload hashes, so payloads can expire under retention while the chain still verifies.
- **The model gateway.** Three adapters, one per wire-protocol family (Messages-style, Responses-style, Chat Completions-style), written directly over HTTP with no vendor SDK. A provider is configuration. A **qualification suite** measures each model's capabilities (30 runs for tool calling and structured output), and a task is refused on a model that has not qualified for what its skill needs. No silent fallback to another model.
- **Data residency.** Each workspace has a policy mapping data classes (PUBLIC, INTERNAL, CONFIDENTIAL, SECRET) to provider localities (this computer, the local network, online). The locality is computed from the address actually connected to. Secret data never goes to any model.
- **Context and manifests.** Each model call is built fresh in ordered slots (platform rules, task, agent, skill, memory, tools, history, untrusted data), each with a budget, and writes a manifest of every item with its version, provenance, taint and data class.
- **Skills.** The portable Agent Skills format (`SKILL.md`) plus an enforceable Delego manifest (`delego.yaml`): requested tools, required model capabilities (never a model name), schemas, limits, evals. Pinned by digest. Each first-party skill has a **check by code** (for example, every citation must be a passage a tool returned in the run).
- **Agents.** Definitions in Core, versioned and pinned by a run; an agent may only narrow its skill's tools.
- **Memory.** Curated only (ADR-017): a model may propose a fact with its passages; it becomes memory only when the person keeps it, in the native confirmation.
- **Routines.** A schedule that creates ordinary tasks, one per `(routine version, scheduled instant)`, with explicit policies for missed firings and daylight-saving changes.
- **MCP.** Remote tool servers added by the person; every tool reviewed before use; annotations are hints, never authority; a changed tool is blocked until reviewed again.
- **Standing permissions (grants).** Narrow, expiring, revocable, made from an approval card and confirmed natively.
- **The desktop.** Places for operating (Control room, Work, Workflows), building (Agents, Skills, Agent Studio, Connections), knowledge (Library) and governing (Permissions, Activity). Four voices kept visually apart: the person, the model's text, Delego's own cards (the only ones with actions), and untrusted content. `docs/ux.md` is its specification.

### 4.5 The workloads that test the platform

| Workload | What | Milestone |
| --- | --- | --- |
| W1 | An evidence report from documents and an added file, every claim cited | M2, M3 |
| W2 | Publishing that exact report version to a disposable repository, approved and receipted | M4 |
| W3 | A table extracted from documents, a citation per cell | M5 |
| W4 | Several agents on separate documents, checked by a coordinator, merged, then published | M6 (in progress) |

They test the platform; they do not define it. Q22 keeps workload words out of the core.

---

## 5. Security in one table

From `security.md` §14, shortened:

| Threat | Control | Gate |
| --- | --- | --- |
| Injected text asks to upload files | Taint, data policy, fixed destinations, approval | Q5, Q6 |
| An approval reused for edited arguments | Digest binding, single consumption | Q2 |
| A crash causes a duplicate write | Ledger, idempotency keys, receipts, reconciliation | Q1, Q3 |
| A compromised web view approves an action | Native confirmation outside the web view | Q8 |
| Another process connects to or impersonates the pipe | DACL, client and server identity checks, random pipe name | Q9, Q17 |
| Confidential data sent to a remote model | Data policy, locality by connected address | Q19 |
| A system proxy or DNS rebinding moves a request | Proxies disabled, address checked at connect time | Q19 |
| Vendor lock-in through a hidden dependency | SDK bans, name confinement, capability-only manifests | Q20 |
| The record edited afterwards | Hash-chained events | Q21 |
| Path traversal or a reparse point | Logical names, path rules, no links | Q4 |

---

## 6. What you need, explicitly

### 6.1 To build and run Delego

- Windows 11 x64 (ADR-004).
- Git; `rustup` (the repository pins the exact Rust toolchain in `rust-toolchain.toml`); Visual Studio Build Tools 2022 with "Desktop development with C++"; Node.js 24.20.0 for the desktop; WebView2 (part of Windows 11); `cargo-deny` 0.20.2 and `cargo-audit` 0.22.2.
- The exact commands are in `AGENTS.md` ("Commands") and `README.md`: `cargo build --workspace`, `bash ci/check-all.sh`, Core with `--role core --data-dir <folder>`, `ctl` with `--role ctl`, the desktop with `npm run tauri dev` in `apps/desktop`.
- A model: a provider key stored with `save-key.ps1` in Windows Credential Manager (never on a command line, never seen by an assistant), or a local OpenAI-compatible server.
- Always a separate data folder (`--data-dir`) for anything that is not real use.

### 6.2 To work the same way

- **A specification before code:** what the product is, what it promises, what it will not do, and what it protects against.
- **One instruction file for assistants** with the rules, the stop-and-ask list and the exact commands; keep it current.
- **Milestones with gates** written as tests, and only the next one or two planned in detail.
- **ADRs** for every decision, with dated history, and an ideas file kept apart from them.
- **A local script that runs every check** and stops at the first failure; CI as the second check.
- **Fakes for every external party,** recorded real traffic, failpoints, and looped process-level suites.
- **An owner who decides** and does the few things only a person should do, and **independent reviewers** for the code that holds authority.
- **Time and discipline:** the method is slower per feature at first, and much faster once the foundations hold.

---

## 7. The state today (29 November 2026)

**Built and proven (M0 to M5):** the ledger, policy, dispatcher, run engine and recovery; the hardened pipe and `ctl`; the model gateway with three protocol families, qualification and data residency; the context builder and manifests; the artifact store and full-text retrieval; skills with checks by code; the desktop app with native confirmations, file dialogs and credential prompts; the first connector (publishing to a repository) with reconciliation; accounts that wait for a new token; agents in Core; standing permissions; tables (W3); curated memory; routines; the MCP client with reviewed tools, used live with a public documentation server; skills written in the app; a worker that drives several runs at once.

**In progress (M6, branch `m6`):** plans that Core runs (ADR-034), owned outputs and `artifact.read`, the work board and typed notes, the coordinator agent with its closed list of moves, plans in the Workflows screen, fast frontend tests.

**Planned:**
- **M7, daily-use hardening:** installer, signing, backup and restore, migrations, updates (ADR-030), retention and deletion, diagnostics, a run bundle that can be verified without Delego, a bounded relationship view.
- **M8 and later, by evidence only:** a sandbox, code execution, more connectors, remote workers, other platforms.

**Known gaps** (from the external audit and later research, not yet planned as tasks):
- documents are read only as `.md`, `.txt`, `.csv` and `.json`, so PDF, Word and Excel are missing;
- no compaction of long run histories;
- cost in money is not shown;
- no real daily use yet, since every live run used synthetic data.

---

## 8. Ideas that are open

From `docs/ideas.md` (none of them is accepted until a milestone task says so), and from explorations since:

| Idea | In short | State |
| --- | --- | --- |
| I-1 Delego Gate | An MCP proxy in front of existing assistants, so their tool calls go through Delego's policy, approvals and record | Open |
| I-2 Plan approvals | Approving a whole plan of actions instead of each one | Partly deferred; plans approved in M6 approve no action |
| I-3 Per-value provenance | Taint per value instead of per run | Open; decided when a workload needs untrusted values to steer actions |
| I-4 Model report card | "Can this run locally?" from real runs | Open |
| I-5 Draft-first connectors | Connectors that create drafts before publishing | Deterministic naming taken in M4; drafts open |
| I-6 Sans-IO engine with simulation | Deterministic simulation of the run engine | Open |
| I-7 Mutation testing | A gate that mutates the security-critical crates and expects tests to fail | Open |
| I-8 Positioning | Professionals in the EU and Benelux who must keep client data confidential: accountants, lawyers, consultants | Open, before any public release |
| I-12 to I-14 Agent teams | Plans run by Core, shared state, no overlap | Accepted into M6 (ADR-034) |
| I-15 Organizational knowledge | Delego as a governed intelligence layer for a team or a company: entities and relations with provenance and time, three tiers (from a system of record, inferred by a model, confirmed by a person), source-level permissions, then teams | Kept as an idea; a first prototype (an IT dependency map of a synthetic company) after M7 at the earliest |

Explored on 27 November 2026 (research notes, not decided):
- Ideas taken from public documentation of another agent product, translated through Delego's rules (ADR-031):
  - documents in PDF and Word, converted in an isolated process;
  - standing permissions derived from a trial run, instead of letting a model approve risky actions;
  - one bounded repair round after a failed check by code;
  - side questions that may only read;
  - comments on a report or a table cell that start a follow-up;
  - a tool that reads a public web page as text.
- What was rejected, and why:
  - approvals by voice or from a phone (ADR-012);
  - a model that approves actions;
  - hooks that fail open;
  - HTML from tool servers in the main window;
  - a marketplace.

---

## 9. An outside view: what to keep in mind

Written by the assistant that audited the project; opinions, not decisions.

- **The engine is the strong part.** The authority model, recovery and provenance are rare in agent products, and they are what a professional who must prove where client data went will pay for.
- **The product part is behind the engine.** The next gains come from real use on real documents, an installer, and one outside pilot user, not from new mechanisms.
- **Keep the discipline where it pays:** tests first, independent reviews and the 20-run suites for the security-critical crates. Use a lighter process for the user interface and the documentation.
- **Keep the canonical architecture short.** Its "as built" paragraphs have grown into a changelog; details read better next to the code or in the walkthroughs.

---

## 10. If you want to start a project this way

1. Write the product contract first: what it promises, what it will never do, and what it protects against. Write down what is out of scope just as clearly.
2. Make the first milestone the invisible foundation: the record, the state machines, the decision function, and their tests. User interface later, real side effects last.
3. Write one instruction file for every AI assistant, with a "stop and ask" list. Treat the assistants' output as code from a fast, tireless contributor who must still be checked.
4. Turn every rule you care about into a check: an architecture test, a lint, a dependency ban, a gate test that CI protects.
5. Record every decision as an ADR with its date, and keep ideas in their own file.
6. Verify every external fact from official documentation, and write down where and when you checked it.
7. Fake everything external, record real traffic early, and run live early on safe data.
8. Have code that holds authority reviewed by someone, or something, that did not write it.
9. End each milestone with a gate and a plain-language walkthrough you can actually follow.

---

## 11. Where to look in the repository

Reading order, about two hours for the essentials:

1. `README.md`: what it is, how to build.
2. `AGENTS.md`: how the assistants work here.
3. `docs/architecture.md` §1 to §8: the product contract and the runtime model.
4. `docs/security.md` §1 to §5: what is protected, the policy, approvals.
5. `docs/decisions.md`: the ADR index, then ADR-012, ADR-024, ADR-027, ADR-033 and ADR-034.
6. `docs/review/M1-policy-and-dispatch.md` to `docs/review/M5-generality.md`: the milestones explained in plain language, linked to code and tests.
7. `docs/milestones/M5-generality.md`: what a milestone file looks like in practice, with its "taught us" section and its dated statuses.
8. `docs/review/2026-11-15-external-audit.md`: what an outside review found and how it was used.
9. In the code: `crates/delego-policy/src/lib.rs` (the whole policy in one file), `crates/delego-tools/src/dispatcher.rs`, `crates/delego-ledger/src/dispatch.rs`, and `tests/architecture/`.
