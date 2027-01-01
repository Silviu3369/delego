# Delego — Architecture Specification v0.3.1

Date: 1 November 2026 (v0.3 baseline: 31 October 2026)
Status: **Canonical baseline.** Supersedes v0.3, v0.2 and the earlier arc42 draft ("Project X" / "Achates").
Owner: Silviu
Companion documents: `security.md`, `model-gateway.md`, `quality-gates.md`, `decisions.md`, `milestones/`, `sources.md`, `ideas.md` (not accepted), `../AGENTS.md`

---

## 0. How to read this document

This document says **what** Delego is and **why** it is shaped this way. The milestone files in `docs/milestones/` say **what to build next**. When the two disagree, stop and raise it; do not silently pick one.

Words used precisely:

- **MUST / MUST NOT**: a rule. Breaking it fails review.
- **SHOULD**: the default. Deviating needs a written reason in the pull request.
- **Candidate**: a technology or crate that looks right but is verified (version, licence, behaviour) before it is added.

### Changes in v0.3.1

| Area | v0.3 | v0.3.1 | Why |
| --- | --- | --- | --- |
| Vendor independence | Provider-neutral gateway; instructions in `CLAUDE.md` | ADR-027: no vendor SDK, vendor names only in `delego-models`, capability-only manifests, `AGENTS.md` as the single tool-neutral instruction file, Q20 | Owner requirement: no dependency on Claude, Codex or any other vendor or tool |
| Approvals | Decided in the UI | Approve completes only after a native confirmation outside the WebView; `ctl` approvals only in dev builds (ADR-012) | A compromised WebView could otherwise approve; any user process could run the real `ctl` |
| Local MCP servers | "Malicious package" in scope | Malicious local MCP *processes* are same-user code: out of scope until ADR-028 (AppContainer) | v0.3 contradicted ADR-024 |
| Named pipe | Name from the SID; client checks server path and signature | Random name component; client checks the server's user SID first | Another user could squat a SID-derived name or run the same signed binary |
| Action digest | Concatenated fields | SHA-256 over one RFC 8785 object with a domain tag; safe-number rule | Concatenation is ambiguous; JCS loses precision above 2^53 |
| Network confinement | "HTTP client directly or transitively" | Direct external dependency rule plus clippy `disallowed-types` for sockets | The old wording failed as soon as `runtime` depended on `models`, and missed `std::net` / `tokio::net` |
| SQLite | "One writer thread" | One writer per process; Core and worker both write; `BEGIN IMMEDIATE` everywhere | Two processes write; deferred upgrades can fail with SQLITE_BUSY in WAL mode |
| Events | Per-run sequence plus outbox | Global sequence, no outbox, hash chain per stream (Q21) | Home needs global order; the events table already is the outbox; "verifiable" needed a mechanism |
| Egress | Address checks | System proxies disabled; checks on the connected address; table for special ranges | Proxies and DNS rebinding bypass address checks |
| Qualification | N = 5, all must pass | N = 30 for tool calling and structured output; pass counts reported; bound to model identity | 5/5 still allows a ~45% failure rate; models change behind the same id |
| Crate rules | 6 rows | Complete matrix; test code never in release builds | An incomplete table cannot be enforced |
| M2 gate | W1 on one hosted provider | W1 on two providers that speak different protocol families | Proves vendor independence instead of assuming it |

### Changes from v0.2

| Area | v0.2 | v0.3 | Why |
| --- | --- | --- | --- |
| Executables | Three (desktop, core, worker) | Two: `Delego.exe` (Tauri) and `delego-engine.exe` with roles `core`, `worker`, `ctl` | One engine binary to sign, ship and update; roles stay separate processes |
| Providers | OpenAI + Anthropic first, local "later" | Three wire-protocol families from M2; local and any OpenAI-compatible endpoint are first-class | Owner requirement: any model, including local |
| Model capability | Profiles | Profiles **plus a qualification suite**; a model cannot be assigned to a workflow it has not passed | Weak or local models fail tool calling; the platform must know before it runs |
| Data residency | Not addressed | Per-workspace policy deciding which providers may receive which data | "Local" must be enforceable, not a hope |
| Named pipes | "Authenticated local user boundary" | Explicit DACL, remote clients rejected, first-instance flag, server identity verified by the client | Default pipe security grants read access to Everyone |
| Threat scope | Implicit | Same-user malware and administrators explicitly out of scope | Windows cannot separate processes of the same user; claiming otherwise is false |
| OAuth | Contradicted "no TCP port" | Loopback redirect with PKCE only during a sign-in flow (ADR-022) | Native-app OAuth needs a redirect target |
| `unsafe` | Not addressed | Forbidden everywhere except one small Windows crate | Keeps the reviewable surface small |
| Tauri | "Tauri 3 prereleases excluded" | Pin a stable 2.x release; any major upgrade needs an ADR | No Tauri 3 release was found; the rule is the same either way |
| Roadmap | M0–M6 | M0–M7, UI before the first real side effect | Human approval needs a real UI before a real write |

---

## 1. Introduction and goals

### 1.1 Product contract

Every feature MUST preserve these promises:

1. Every task belongs to an explicit workspace and owner.
2. Every run starts with bounded authority.
3. Every run has bounded compute, time and cost.
4. Every consequential action has a durable operation record.
5. Every output has provenance.
6. Every interruption has an explicit recovery policy.
7. No model response alone can create authority or declare a consequential operation complete.
8. No workload depends on one model vendor, and the user's data stays readable and exportable without Delego (ADR-027).

A conversation is one way to specify and clarify work. It is not Delego's state model. The durable domain model is.

### 1.2 Objective

Controlled, inspectable and recoverable AI-assisted work across applications and data sources, **with any model the user chooses**: hosted (Anthropic, OpenAI, DeepSeek, Qwen and others) or local (Ollama, LM Studio, llama.cpp-style servers).

The platform eventually supports specialised agents, skills, external applications, MCP servers, local tools, routines, memory, knowledge, artifacts, human approval, multiple providers, optional sandboxed code execution and optional remote workers. None of them may bypass the authority model.

### 1.3 Non-goals for the pilot

Multi-user operation; cloud-hosted Delego; unrestricted shell; unrestricted browser automation; executing model-written code; remote workers; automatic skill installation; autonomous permission escalation; automatic permanent memory; destructive or bulk actions; a graph database; a plugin marketplace; automatic model routing.

### 1.4 Quality priorities

1. Control 2. Recoverability 3. Inspectability 4. Security isolation 5. Provider independence 6. Extensibility 7. Desktop usability 8. Performance 9. Developer convenience

Control beats convenience. Recoverability beats speed. Explicit behaviour beats framework magic. Correctness beats less code.

### 1.5 Reference workloads

These test the platform; they do not define its domain.

**W1 — Evidence report (read-only).** Input: selected workspace documents, one external information source, and approved memory once memory exists (M5). Output: an immutable report artifact with citations, a context manifest per model call, and no external side effect.

**W2 — Approved publication (side effect).** Input: an immutable artifact from W1. Action: send or publish that exact artifact version to a user-selected disposable destination. The approval shows destination, account and artifact hash; it is bound to the action digest; a receipt is stored; an ambiguous outcome is reconciled, never blindly retried.

**W3 — Generality.** Introduced after W1 and W2 are stable. Materially different from report writing (different tools, different output contract, for example a structured data extraction into a table artifact). Purpose: expose hidden report-specific assumptions in the core.

As decided (Silviu, 14 Nov 2026, M5 T5.0), W3 is a table extracted from documents by the agent Collator.
- **The artifact.** One JSON artifact holding a column schema (name, type, description) and the rows. Every cell holds its value and the passage it came from (`source_id`, `passage`). The skill's output schema checks it; the media type is `application/json`.
- **In the app.** It is shown as a table, with a CSV copy on offer. The CSV is never a second source of truth.
- **As built (M5 T5.4)**, the first-party skill `delego/extract-table`, followed by the first-party agent Collator (`skills/extract-table`):
  - **The table.** Its `columns` each have a `name`, a `type` and a `description`. Its `rows` are lists of cells, and each cell holds its `column`, its `value`, and the `source_id` and `passage` its value is read from. Its `gaps` list what the documents do not give.
  - **Values.** A value is text written as its column's type says: `text`; `number`, a decimal with `.` and no separator, unit or currency; `date`, `YYYY-MM-DD`. Tool schemas take one type per field, so the type lives in the column.
  - **A missing value.** A cell the documents do not give is left out of its row and named in `gaps`, never guessed.
  - **The rubric** (`delego_skills::evals::judge_table`) finds `no_table`, `not_json`, `not_a_table` (the schema's rules, columns named once), `empty_table`, `column_unknown` (a cell in an undeclared column, or a column twice in a row), `value_not_of_its_column`, `citation_unknown`, `citation_not_read` and `tool_outside_skill`.
  - **The run check.** `ctl run check` applies the same rubric to a run of this skill, with the checks W1 has (`delego_skills::acceptance`).

**W4 — Agent teams.** M6's gate workload (ADR-034, §14). Several Investigators read one document each, as a fan-out. A coordinator checks each report against its brief and its checks by code. A merge step writes one report from the reports that passed, each finding with its passage. The merged report is published through W2, after the person's approval in the native confirmation.

As decided (Silviu, 6 Dec 2026, M6 T6.9) and built:
- **The Editor merges.** The first-party agent Editor (`delego/editor`) follows the skill `delego/merge-reports` (`skills/merge-reports`). Its tools are `artifact.read`, `source.read` and `artifact.write`: no search, no inbox. It reads every report its step is given, whole, and reads again every passage it cites. A citation in an input report is a claim, never a reading: no trust passes from one model's report to another's. Its output has the evidence report's shape.
- **The merge's check by code** (`delego_skills::evals::judge_merge`) is W1's rubric plus:
  - every citation is a passage the merge's own run read. A passage or an address seen only in an artifact counts as not read, since an artifact's text is what a run wrote (`Reads::from_receipts`);
  - every input its plan step was given is read whole with `artifact.read`, from its start to its last part (`input_not_read`). `ctl run check` gives the rubric the step's pinned inputs;
  - every citation is one an input report, read whole, made (`citation_not_in_inputs`, found live): the merge keeps its inputs' citations and adds none of its own.
- **The publication is the plan's last step.**
  - A Courier step names the account the person chose when writing the plan. Core refuses a plan with a step that runs once, whose agent uses a connector's tool and that names no account (`plans::fields_of`). Otherwise the publication would fail only after every other step had run. A fan-out step with such a tool is refused for its class.
  - The step gets the merged report as its one input, its exact version. It acts outside Delego, so it runs alone (§14).
  - The publication asks the person in its own native confirmation. It names the destination and the account, and shows the action's digest, which covers the hash of exactly the version the step was given; the window's card shows that version's path, number and SHA-256. Approving the plan's run approves no action.
- **W2's check by code** takes the version a run was handed either as a task's hand-over or as a plan step's one input (`acceptance::handed_version`); `publish-report` 1.1.0 names either line. An Investigator in a plan writes at the path its step or item owns (`evidence-report` 1.1.0).
- **Tests:**
  - `apps/engine/tests/w4.rs` runs W4 through `ctl` on the fake repository and every protocol family's fake server. One fake model serves every run and answers each request from what it holds: the run's step task or item, and the ids Delego wrote into its instructions (`FakeProvider::start_responding`).
  - The Editor's evals in `skill_evals` (2 positive, 7 negative) each run as a plan step given its inputs.
- **Live** (6 Dec 2026, `deepseek-flash`, from the release window): passed, with the merged report published once to the disposable repository. The [evidence](milestones/evidence/M6-W4-live-deepseek-flash-anthropic-messages.json) and what was found on the way are in M6 T6.9.

**W5 — Organizational knowledge.** M8's gate workload (Silviu, 11 Dec 2026; `ideas.md` I-15's step 1; `milestones/M8-organizational-knowledge.md`). The IT dependency map of a synthetic company: 30 to 50 documents (an inventory as CSV, process descriptions, supplier contracts, incident tickets, an organization chart) and a ground truth written by hand.
- The inventory's relations are imported by code (SOURCE). A model proposes the relations the prose states (INFERRED). The person confirms them in batches (CONFIRMED).
- At least 50 labelled questions ("if server X fails, which processes and departments are affected, which suppliers and contracts apply, and who is responsible?") are answered from SOURCE and CONFIRMED relations only, with the INFERRED ones apart and the gaps named, and checked by code.
- Scripted, the import and the answers must be exact. Live, on DeepSeek within 1 dollar, accuracy is measured and recorded with no threshold.
- Its kinds (server, supplier, …) live in its knowledge schema and skills, never in the core crates (Q22).
- **Live** (13 and 14 Dec 2026, `deepseek-flash`, from the release window, at most $0.23): the imports equal the truth's SOURCE relations; INFERRED precision 0.859 and recall 0.795; no merge proposed (F1 0); 58.7 decisions asked per 100 facts; the 42 INTERNAL questions all answered, each equal to Core's chain and passing its check, 41 exactly the truth's (Label Printing's after the fix of a start known only from proposals). The [evidence](milestones/evidence/M8-W5-live-deepseek-flash-anthropic-messages.json) and what was found on the way are in M8 T8.9.
- **As built (M8 T8.9; Silviu, 13 Dec 2026).** Two first-party agents, installed at start-up without a model as the others: the **Cartographer** (`delego/cartographer`, the skill `delego/propose-relations`) reads a document and proposes what it states, and the **Analyst** (`delego/analyst`, the skill `delego/impact-analysis`, first-party and enabled at start-up since T8.9) answers an impact question from Core's chain. Both are fanned out by a plan: one item per document for the Cartographer, a step with no output, its runs' work being what they propose; one item per question for the Analyst, each item owning its answer. A run that works on an item of the plan's own list is asked the item: the impact check takes its question from the step's task and that item (`acceptance::question_of`), never from an item a coordinator added. Scripted end to end in `apps/engine/tests/w5.rs`, on every protocol family.

**W6 — Sources that sync.** M9's gate workload (Silviu, 18 Dec 2026; `milestones/M9-sources-that-sync.md`): "W5 kept fresh". W5's documents live in one folder of a repository that Delego syncs through the account's token, then change in a controlled set (prose edited, the inventory changed, a document added, removed, renamed, changed and changed back), with a sync after each.
- Each sync reads only what changed; each change must be caught at the next sync, and every relation it touches marked as needing a look. Nothing in the knowledge layer changes without the person (ADR-035).
- Synced content is untrusted, as the inbox's is; a hostile repository (names, links, sizes, a moving head, a document telling the model to act) gains nothing.
- Through `ctl` on the fake server, exact against W6's truth; live once on W2's test repository, with the Cartographer proposing again on the changed documents on DeepSeek, within 1 dollar; the time from a change to its mark measured and recorded.

**W7 — Documents as they are.** M10's gate workload (Silviu, 23 Dec 2026; `milestones/M10-documents-as-they-are.md`): "W5 as it would really look". W5's documents as PDF, Word and Excel files made by the programs people use, with files to refuse and hostile ones beside them.
- Each file is read exactly, with the page, paragraph or row each passage stands on, or refused with its reason. The same documents give the same knowledge as W5's text files, the Excel sheets imported by code as the CSV files are.
- The file is opened in a process of its own, without network and without the person's files; what it returns is untrusted, as the file is, also when the person added it. A hostile file gains nothing.
- Through `ctl`, exact against W7's truth; live once on DeepSeek within 1 dollar; then a folder of Silviu's choice, read on his computer with no model, of which only counts and reasons are recorded.

---

## 2. Constraints

- One user, one Windows 11 x64 PC, local-first, installed desktop application.
- No required cloud infrastructure besides the model and service APIs the user chooses. The user brings their own provider keys.
- No administrator rights for normal operation.
- Most code is written with AI coding assistants; no particular tool is assumed, and instructions for all of them live in `AGENTS.md` (ADR-027). Therefore: security-critical crates stay small and readable; contracts are explicit; invariants are tested; fault injection starts before any live external effect; code is not trusted because it compiles.
- Core language: Rust. UI: React + TypeScript inside Tauri 2. TypeScript is presentation only and MUST NOT own permissions, execution, run lifecycle, approvals, credentials, durable state, policy or recovery.
- The development machine has no GPU. Local-model support is tested with small CPU models, a remote machine on the LAN, or recorded fixtures. Support does not depend on owning strong hardware.

---

## 3. Context and trust boundaries

Trusted: the logged-in user acting through the Delego UI; Delego's reviewed Rust engine; Delego-managed storage; Windows security services.

Untrusted (data, never instructions): model responses (hosted or local), web pages, emails, documents, search results, connector responses, MCP tool output and metadata, imported skills, generated artifacts, model-written plans, and the WebView frontend itself.

Out of scope for the pilot's protection claims: malware running as the same Windows user, local administrators, and kernel-level compromise. Windows does not isolate processes of the same user from each other; DPAPI and pipe ACLs both resolve to the user. See `security.md` §1.

---

## 4. Solution strategy

A modular monolith, deployed as separate local processes from one Cargo workspace.

```text
                                USER
                                  │
┌─────────────────────────────────▼──────────────────────────────────┐
│ Delego.exe  — Tauri 2 shell + React/TypeScript (WebView2)          │
│ Command Center · Runs · Approvals · Skills · Knowledge · Artifacts │
│ Connections · Models · Routines · Operations                       │
│ (no secrets, no file access, no shell, no network except to Core)  │
└─────────────────────────────────┬──────────────────────────────────┘
                     small typed Tauri command surface
                                  │
                   Windows named pipe (hardened, §10)
                                  │
┌─────────────────────────────────▼──────────────────────────────────┐
│ delego-engine.exe --role core                                      │
│ Registry · Workspaces · Policy decisions · Grants · Approvals      │
│ Scheduler · Event service · Config · Process supervision · Backup  │
└──────────────┬───────────────────────────────────┬─────────────────┘
               │ durable state                      │ spawns/supervises
       ┌───────▼────────┐                           │
       │ SQLite (WAL) + │◄──── leases, ledger ──────┤
       │ managed files  │                           │
       └───────▲────────┘                           │
               │                                    │
┌──────────────┴────────────────────────────────────▼────────────────┐
│ delego-engine.exe --role worker                                    │
│ Run Engine · Context Builder · Model Gateway · Tool Dispatcher     │
│ Retrieval · MCP client · Connector adapters · Reconciliation       │
└──────────┬──────────────────────────────────────────┬──────────────┘
      policy check                                policy check
           │                                          │
  ┌────────▼─────────────────────┐        ┌───────────▼──────────────┐
  │ Model providers              │        │ Tools · Connectors · MCP │
  │ hosted: Anthropic, OpenAI,   │        │ (typed, schema-validated)│
  │ DeepSeek, Qwen, any OpenAI-  │        └──────────────────────────┘
  │ compatible endpoint          │
  │ local: Ollama, LM Studio,    │
  │ llama.cpp-style servers      │
  └──────────────────────────────┘
```

`delego-engine.exe --role ctl` is a command-line client to Core over the same pipe. It exists for development, tests and diagnostics and has no more authority than the UI.

The design rule:

```text
Models propose.
Policy authorises.
Workers execute.
The ledger records.
Code verifies.
```

---

## 5. Building blocks

### 5.1 Desktop (`apps/desktop`)

Renders state, submits commands, requests approval decisions, shows notifications. Does not own run state, policy, credentials, execution, connectors, schedules or outcomes. Talks only to its own Rust shell; the shell talks only to Core. The Rust shell, not the WebView, shows the native confirmation that completes an approval (ADR-012). If Core is not running, the shell starts it as an independent process. Closing the window does not stop runs.

The shell's link to Core (`delego_client::CoreLink`, T3.1): each request opens its own checked connection, so a Core that restarted in between is reached again. When no Core holds the pipe, the link starts `delego-engine.exe --role core` from beside the shell, without a console window, at most once per request, and retries with backoff (50 ms doubling to 1 s, for at most 30 s). A server that is not that executable is refused at once: nothing is sent and no Core is started.

Measured at T0.8 (Tauri 2.12.5, 1 Nov 2026): a process started by the shell with `std::process::Command` survives closing the window; Tauri and WebView2 do not terminate it. Limit of that test: the shell itself ran inside a job object inherited from its launcher, and children inherit it. If Delego.exe is ever started inside a job with `KILL_ON_JOB_CLOSE` (some launchers and terminals do this), Core would die when that job closes. **Decided by Silviu on 1 Nov 2026 (T1.9):** the shell starts Core with `CREATE_BREAKAWAY_FROM_JOB` when the launcher's job allows breakaway. When it does not, Core starts inside the job and the window shows a lasting notice that runs stop when the program that started Delego closes. No out-of-job launcher (Explorer shell or WMI): more `unsafe` code, and process creation through WMI is what security products flag. Both cases are tested.

**The tray icon and notifications (M7 T7.12).** The shell's Rust side does all of it; the WebView only shows the settings and where a clicked notification leads.
- **One desktop per data folder.** The shell first claims a named event, `Local\Delego.desktop.<16 hex characters of the SHA-256 of the data folder's absolute path, lowercased>` (`delego_win::instance`). A second desktop started on the same folder signals the first, which shows its window, and ends. A desktop on another folder has another event. It ends only for an event made by this person at Medium integrity or above (its owner, this user or the owner its own token gives what it creates, and its label); an event another program made first, a sandboxed one at Low integrity for example, is refused. If the event is refused or cannot be made, the desktop says so on its error output and runs alone.
- **The tray icon** (Tauri's `tray-icon` feature). Its tooltip says how many things wait ("Delego: 1 item waits for you", "Delego: nothing waits for you"), that the engine is not connected, or that there is no workspace yet; with notifications off, only "Delego". Its menu has "Open Delego" and "Quit", and a left click opens the window. Quit ends the desktop, the window and the icon; Core goes on, as when the window was closed before (Silviu, 10 Dec 2026).
- **Closing the window.** With "Keep Delego in the tray" on, the default (Silviu, 10 Dec 2026), closing hides the window and the desktop goes on. With it off, closing ends the desktop as before. When the icon could not be made, closing always ends the desktop.
- **What waits.** Every 5 s the shell asks Core for the approvals, the runs and the plan runs (`approval.list`, `run.list`, `plan.list`, and `plan.get` once for each plan version whose name it does not know yet). What waits for the person is an approval, a run waiting for the person's answer (`USER_INPUT`) and a plan run that is `WAITING`; the count is of those. When Core cannot be reached, the tooltip says so and nothing is notified or withdrawn.
- **A notification** goes out once, when something starts waiting: never for what already waited at the desktop's first look, never while Delego's window is the active window, and only when notifications pop up. When the item stops waiting, its notification is withdrawn from the notification centre. At the first look, the notifications a desktop that quit or crashed left there are withdrawn too, except those of what still waits. It is a Windows toast (`ToastText02`: a title and a body), made through WinRT in `delego_win::toast` with text nodes only, never markup. Its AppUserModelID is the app's identifier, `local.delego.desktop`, which the installer puts on the Start menu shortcut, as Windows requires for a desktop app's notifications. A notification that Windows refuses is said in Settings → Notifications. A click reaches Delego only from the pop-up, while the desktop runs (`ToastNotification.Activated`); Windows passes a click in the notification centre to a desktop app through a COM activator that its shortcut names (learn.microsoft.com, "Respond to toast activations"), and Delego has none, so there the click removes the notification and opens nothing: the tray icon opens Delego (seen on Silviu's computer, where Do not disturb shows no pop-ups, M7 T7.15; the activator is idea I-16).
- **Its words** come from `delego_client::notices`: Delego's own sentences and, at most, a name the person gave. An approval names the account or tool server its action would use; a plan is named only when the person wrote its name (a plan an agent proposed is not named). A name loses control, bidirectional and invisible characters and is cut to 60 characters. Never a goal, a question, a step's note, an approval's subject or any other text a model could have written.
- **Clicking a notification** shows the window at the item: Permissions for an approval, the task's page for a question, Workflows for a plan. The WebView learns where through `notice_opened`, which the shell answers when a notification is clicked.
- **Settings** are the shell's own file, `<data folder>\desktop-settings.json` (`{"format": "delego-desktop-settings/1", "notifications": "POPUP" | "QUIETLY" | "OFF", "close_to_tray"}`), written to a `.next` file and renamed over it. A missing or damaged file means the defaults: pop up, keep in the tray.
- **Start with Windows**, off unless the person turns it on, so that routines fire after a restart: the value `Delego` in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, `"<the desktop's own path>" --data-dir "<its data folder, absolute>" --in-tray` (`delego_win::startup`). Each path is quoted as Windows programs read their arguments, so a folder ending in `\` keeps `--in-tray`. `--in-tray` starts the desktop with its window hidden. The setting shows on only when the value is exactly this desktop's command. Turning it on over another desktop's value (another data folder's, another installation's) replaces it and says so; turning it off deletes the value only when it is this desktop's. The WebView sends on or off, never a path or a command.

**Installed (M7 T7.6).** Delego is installed from one NSIS installer that Tauri's bundler makes, for the current user, with no administrator (`bundle.windows.nsis.installMode` `"currentUser"`). Its version is the workspace's (0.7.0 from T7.6), the same in the desktop, the engine (`health.status`, shown in Settings) and the window's npm package.
- **What it installs.** `delego-desktop.exe` and, beside it, `delego-engine.exe`, where the shell starts Core, `delego-verify.exe` (M7 T7.10) and `delego-reader.exe`, where the engine starts it (M10 T10.7, §5.9), plus its uninstaller. The engine is a Tauri external binary added only when the package is built (`tauri.package.conf.json`), because `tauri-build` copies external binaries on every build of the desktop and fails without them. Both are release builds with no test-support feature, and the package script refuses an executable that holds a string only test-support code has.
- **Where.** `%LOCALAPPDATA%\Programs\Delego` by default, Windows' folder for programs installed per user. Tauri's own default for a per-user install is `%LOCALAPPDATA%\<product name>`, which is Delego's data folder. So Delego's installer script is Tauri's template with that one line changed (`apps/desktop/src-tauri/installer/installer.nsi`). A test checks that the rest is Tauri's file byte for byte, and that it comes from the CLI the workspace locks (`tests/architecture/tests/package.rs`).
- **Never into a data folder.** Delego's own hooks (`installer/hooks.nsh`) refuse an install folder that is `%LOCALAPPDATA%\Delego` or that holds a `delego.db`. Uninstalling removes only the files it installed and the folder once it is empty. The uninstaller's "delete the app data" removes `%LOCALAPPDATA%\local.delego.desktop`, the WebView's own folder, never the data folder.
- **The engine is closed first.** Installing over an installed Delego, or uninstalling it, closes the engine beside the desktop as Tauri's template closes the desktop. Core is built to survive being stopped.
- **WebView2.** Windows 11 ships the runtime. The installer downloads Microsoft's bootstrapper only when the runtime is missing (`downloadBootstrapper`) and adds nothing else that downloads.
- **Build-time downloads.** NSIS 3.13 and Tauri's NSIS plugin, both of them pinned and recorded with their SHA-256 in `docs/dependencies.md`. `ci/package.sh` downloads them into `target/.tauri` (`bundle.useLocalToolsDir`) and checks them before the bundler uses them, and the bundler checks its own SHA-1s. The installer is compressed with zlib. The bundler's default, LZMA, would put NSIS's LZMA module into it, and that module is under the Common Public License, outside the allow-list.
- **Tests.** `ci/package.sh` builds the package and lists what it installs and where. `ci/package-install-test.ps1` checks the package end to end:
  - an install into a data folder is refused;
  - it installs silently into a test folder;
  - the installed engine and desktop start Core on a test data folder;
  - it uninstalls, and the data folder is unchanged.

  On Silviu's computer it runs only with his yes.

**Signed update packages (M7 T7.7, ADR-030).** An update package is one file, `Delego_<version>.delego-package`: the bytes `DELEGOPK`, the manifest's length, the manifest (JSON: format, product, version, the installer's size and SHA-256), a 64-byte Ed25519 signature over a fixed context line and the manifest's exact bytes, then the installer. `crates/delego-package` makes and checks it. It depends on no other Delego crate, so its independent review covers all of it.
- **The check.** It reads the file once, from start to end. It believes nothing in the manifest before the signature verifies with the key the build trusts. Then it requires the product `Delego`, a version newer than the running one (MAJOR.MINOR.PATCH, compared by number), and an installer of exactly the manifest's size and SHA-256 with nothing after it. Each refusal has a code and a sentence for the person: `not_a_package`, `bad_signature`, `malformed`, `other_product`, `not_newer`, `installer_changed`, `unreadable`.
- **Which key.** A release build trusts only the release key, whose public half is compiled in (`RELEASE_PUBLIC_KEY_HEX`). A development build (`dev-fakes`) trusts the test key instead, whose seed is in the source (feature `test-key`, test-only). `ci/package.sh` checks that the release engine holds the release key and that neither release executable holds anything of the test key.
- **The key and the signer.** `tools/package-signer` (`delego-signer`, never part of Delego) generated the release key once and keeps its seed in Windows Credential Manager as `delego/signing/release`, on this computer only; `key generate` looks for a stored key and stores a new one under one lock, so it never replaces one. It signs only an installer named for the source's version, only one that `ci/package.sh` recorded after all its checks passed (`<installer>.checked`, its SHA-256), and only with the key the source trusts. It reads the installer once, makes the package beside its place, checks it as an installed Delego would, and puts it in place only then. `bash ci/sign-package.sh` runs it and has the release engine check the result. Losing the key means installed copies accept no new package (`README.md`).
- **Where it runs.** `ctl package check <file>` runs the check without Core. Core's update from a file (T7.8) runs it on its own copy. `Accepted` can be made only by the check, and describes the bytes as they were read: whoever uses the file afterwards hashes what it reads again.

**Updates from a file (M7 T7.8, ADR-030).** Settings → Engine → Updates says which version runs and how the last update ended, and has "Install an update from a file…". Nothing is downloaded; the person brings the file.
1. **The file.** The shell shows the Windows open dialog (`Pick::UpdatePackage`, `*.delego-package`); the WebView names no file (`update_choose` takes no arguments).
2. **The check, on Core's copy** (`update.check`, `apps/engine/src/update.rs`). Core copies the file into `<data folder>\updates` (nothing larger than a package can be) and checks the copy against the key the build trusts and the version it runs: its own, never a value from the request. It then takes the installer out of the copy (`delego_package::extract_installer`): exactly `installer_bytes()` from `installer_offset()`, hashed as it is copied and kept only with the signed manifest's SHA-256. The copy is removed. A refused package leaves nothing behind, and its reason reaches the window as the check says it ("Not installed: The package is not signed with Delego's key, …"). Core keeps, in memory, the one package it checked last.
3. **The native confirmation** (ADR-012) shows what Core read in the signed manifest, never the file's name: the running version and the new one, that the package is signed with Delego's key, the installer's size and SHA-256, and what happens: a backup first, work in progress pauses and continues after, approvals waiting stay waiting. `update.install` then names that package exactly (its check's id, version, size and SHA-256, `change_subject`); Core installs nothing else, and from the desktop nothing without the confirmation. `ctl` cannot install in a release build.
4. **Core, on yes.** It hashes its installer again and records the intent (`workspace.update_started`: from, to, size, SHA-256). It stops its worker (killed and waited for, a stop recovery already handles, §8), so the backup it then makes holds every effect recorded and none is made after it: a backup of the kind `BEFORE_UPDATE` (§11.4), then `workspace.update_ready` with the backup's id. A worker that does not stop in 30 s, or a backup that fails, ends the update there (`workspace.update_ended`, `NOT_STARTED`): the worker starts again and Core goes on. Otherwise Core answers `update.ready`; once the shell has closed that connection, Core stops. A package's check and an install hold one lock, never waited for, so a check and an install never overlap: while Core stops it starts no scheduled work and checks no other package. Nor does one begin while Core takes a document (M10 T10.7): reading it may take minutes on a thread that outlives Core's answer, and the shell, which waits for a short while, would give up half way. The install is refused before anything begins, the package stays checked, and once it began no document is taken. A sync holds no update up, as its repository could make it read for hours: it is cut off as by any stop and closed at the next start.
5. **The shell.** It opened Core's process while connected to it, checked as every connection is, and waits on it until Core has ended, so its executable is free. From the moment it asks, its link starts no Core and reaches none (the flag is set under the lock that starts Core, and looked at before every retry). It then opens the installer with sharing that refuses writers, hashes it once more against what Core checked, and, while it holds it, starts it outside its job (`delego_win::spawn_outside_job`) with exactly `"<data folder>\updates\Delego_<version>_setup.exe" /S /R /UPDATE /ARGS --data-dir "<data folder>"`, and exits. Backslashes at the folder's end are doubled, as Microsoft's argument rules need before a closing quote. In a job it cannot leave (Delego started by a program that forbids it), closing the job would stop the install half way, so it starts nothing and the window says why. `/S` is NSIS's silent install (NSIS manual §3.2); `/R` makes Tauri's NSIS template start Delego again once installed, with the arguments of `/ARGS`, which come last as their value runs to the end; `/UPDATE` is its update mode, which leaves the Start menu and desktop shortcuts as the person left them and does not install WebView2 again (M7 T7.15; without it an update made removed shortcuts again) (Tauri's `installer.nsi`, `.onInstSuccess`; FileFunc's `GetOptions` keeps the quotes, which do not surround the whole value). The install is per user, so nothing asks to elevate. A desktop still open would be closed by the installer itself (`CheckIfAppIsRunning`, through the Restart Manager, in silent mode). Only a finished install starts Delego again: an installer that fails starts nothing, and the next time the person opens Delego, it says the update was not installed.
6. **The new version starts** on the same data folder and starts Core, which migrates behind its own backup (T7.5) and recovers as after any stop: runs in flight are taken up again, an operation whose effect is unknown is reconciled, never made again, and pending approvals stay pending for the same digest.
7. **The next start records how it ended**, once: `INSTALLED` when Core runs the version the update was for; `NOT_INSTALLED` when the same version started again (the installer did not start or did not finish; nothing was lost, and the backup is kept); `NOT_STARTED` when it ended before Core stopped; `RESTORED` when the workspace was restored (§11.4) from a backup made during the update, which holds its start and not its end, so how it ended is not known. The window shows it; `ctl update show` prints it. The updates folder is emptied at each start.
- **A tool whose contract changed.** A newer build may change a tool (its version, class or egress). An approval asked for with the old tool is neither dropped nor approved for nothing: `approval.pending` says why it needs a new approval (`needs_new_approval`), the card offers only Deny, and Core refuses to approve it with that reason. The dispatcher would refuse the call as changed anyway (§8.2, "Tools pinned").
- **Same-user malware** that swaps the installer between the shell's last check and its start is outside the pilot's claims (§3). The handle that refuses writers narrows that window as far as a program of the same user can be kept out, and Windows keeps a running executable from being changed.
- **Tests.** `apps/engine/tests/update.rs`, through `ctl link-probe`, which runs the shell's own `install_update` and records the installer it would start; and the recovery suite's `q16_an_update_to_a_newer_build_…`, where a development build plays the newer version (`dev-version` in the data folder) and its fake tools a changed contract (`DELEGO_DEV_FAKE_TOOL_VERSION`). The full install from version N to N+1 is the clean-machine job (T7.14).

### 5.2 Core (`delego-engine --role core`)

Long-lived. Core takes its pipe before it opens the database or the content store (T3.1): a second Core on the same data directory, which the shell may start while another is starting, stops there with exit code 4 ("already running") when the holder is the genuine Core, or 3 when it is not (a possible squatter, security.md §6); it never runs the start-up reconcile that would remove the first Core's writes in progress. Owns the registry (workspaces, agents, skills, tools, providers, models, connections, routines), grants, approvals, the scheduler, configuration, event fan-out to UI clients, health, backup and migration coordination, and supervision of the worker. Core runs the worker inside a Windows job object with kill-on-close, so a worker never outlives Core; fencing (§8.6) remains the guard against a worker that is still finishing a request when a new one starts. Runs without a Windows Service; "start at sign-in" is an explicit user setting, needed only for routines.

### 5.3 Worker (`delego-engine --role worker`)

Claims runs through leases, executes them, builds context, calls the model gateway and tool dispatcher, enforces budgets, maintains taint, writes operation intent and receipts, reconciles unknown outcomes and checks completion. It never grants itself authority.

As built (M5 T5.19, external audit F3; Silviu, 21 Nov 2026): the worker drives several runs at once, each as its own task on its one thread (a `LocalSet`), in two lanes (`apps/engine/src/lanes.rs`): **runs**, at most four doing their work (model and tool calls) at once, the others waiting their turn; and, beside them, **checks**, at most four reconciliations or closings of cancelled runs, which call no model and so never wait behind the runs. A run is driven by one task at a time; between workers its lease does the same (§8.6). The database keeps its one writer. It looks for runs when Core wakes it, when a run it drives stops, and at least once a second. A run whose drive failed (the store or its tools could not be read) is driven again after a pause that doubles at each failure in a row, from one second to a minute, never at once (`Backoff`, ninth independent review, 30 Nov 2026). Its work, its reconciliation and its closing each have their own pause, so closing a cancelled run never waits out the pause of its failed work (tenth independent review). The worker starts a run for one of these purposes, and the lane follows from it (`Purpose::lane`). A reconciliation that finds the outcome queues the run and ends its drive (`Drive::Reconciled`): the run's work goes on in the runs lane, so at most four runs work at once and a closing never waits behind work in the checks lane (eleventh independent review). So a run in a long model or tool call no longer delays another run, a reconciliation, or the closing of a cancelled run. Tests: `apps/engine/tests/concurrency.rs` (a run in a 12-second call delays neither another run nor a cancellation; six slow runs, at most four at once; every lease claimed and released by one driver at a time, from the event record; a run whose drives keep failing claims its lease a few times in six seconds, not hundreds, and is closed within seconds once cancelled), and the recovery suite, whose every Q1 case kills the worker with a second run in a long model call (§19).

### 5.4 Policy (`crates/delego-policy`)

A pure crate: no I/O, no clock reads (time is an input), no randomness. Input is a fully resolved `ActionRequest` plus the current grants, revocations, approvals, budgets and taint. Output is `Allow`, `RequireApproval { reason }` or `Deny { reason }`, with the policy version. Models are never consulted. Details in `security.md` §4.

### 5.5 Tool dispatcher (`crates/delego-tools`)

The only path from a run to any side effect or tool egress. Validates arguments against the tool schema, canonicalises them (RFC 8785 JSON), computes the action digest, asks policy, checks and consumes approvals, resolves credentials outside model context, applies timeouts and response limits, records attempts and receipts, propagates taint. There is no bypass, including for routines, skills, MCP servers and internal subsystems.

### 5.6 Model gateway (`crates/delego-models`)

The only path from a run to a model. Owns the Delego message model, the protocol adapters behind one `ProtocolAdapter` interface, capability profiles, qualification results, streaming, usage and egress checks. Provider wire types never leave the adapter modules, and vendor names never leave this crate (ADR-027). Full design: `model-gateway.md`.

### 5.7 Context builder (`crates/delego-context`)

Builds a fresh context for every inference, in this order, each slot with a token budget:

1. platform rules
2. task and acceptance criteria
3. run constraints (limits, remaining budget)
4. workspace configuration
5. agent definition
6. selected skill content
7. approved memory
8. the work board of the run's plan, for a plan step (the `board` slot, M6 T6.3): written by Delego from the plan's record when the step started; names, versions and statuses only
9. authorised retrieved content (the `retrieved` slot; named `evidence` until M5 T5.5, which keeps workload words out of the core, gate Q22)
10. available tools (only those the run may use; large sets deferred)
11. compact run summary
12. untrusted content, fenced and labelled as data (since M6 T6.3 also the notes of a plan's other steps)

Every item carries id, version or hash, provenance, taint and data class. Every call writes a context manifest (§13.3).

Since M5 T5.5 (external audit F5) the whole call's budget is the pinned model's context window (32,000 tokens when none is configured) less the run's output tokens per call, in place of a fixed 120,000; compaction comes later, with its own ADR. As built (M2 T2.11, `delego-context`): each slot and the whole call have a token budget (estimated at about four bytes a token; the provider's reported usage counts after the call). Required items are never dropped: if they do not fit, the run fails with `context_too_long` before any model operation exists, and records why. Optional items that do not fit are dropped, from the last slot backwards, and the manifest says which and why. Because some providers refuse a request whose system prompt, tools or earlier messages changed (thinking blocks, `model-gateway.md` §2.1), no slot holds text that varies between calls, and the run's own history (where the compact run summary will stand) keeps its order; shortening it is compaction, a later task. The engine fills the task (the goal), the agent slot (the run's system texts), the tools (with their registry versions) and the history (model turns and tool results, both tainted); the other slots fill as their sources arrive (skills, memory, evidence, untrusted data).

### 5.8 Registry, retrieval, artifacts

The registry holds versioned records; registration implies neither trust nor permission. Retrieval and the artifact store are described in §13 and §11.

### 5.9 Reader (`delego-reader`, `apps/reader`)

Reads one PDF, Word or Excel file and ends (ADR-037). It holds the parsers of these formats, and nothing else of Delego holds one. Built in M10: the reader in T10.5 and T10.6, the documents it gives in T10.7.

- **One function starts it,** `delego_win::reader::read_document`. It makes a new AppContainer with no capability, removes its folder and its two keys in the registry, makes the process with a token that may write nowhere, in a job and with Windows' mitigations, suspended, and looks at each of these from outside. Only when all are there does the program run its first instruction; otherwise the document is refused as "Delego could not close the reader in".
- **What they say to each other** is in `delego_domain::reading`: a format and the bytes go in, one answer comes back with its length before it. `check` takes the answer whole or not at all, and there is no other way to a `Reading`.
- **A PDF is read twice** (`src/pdf`, M10 T10.6). The library draws each page; Delego's own code goes through the file and the page's instructions beside it, repairs nothing and guesses nothing, and lists the texts the page must show. Only when the library draws exactly these are its letters read, with where they stand and what covers them. Where the two differ, the file is refused.
- **It ends with its answer,** or at 30 s of processor time, 512 MiB of memory, 1,000 things held open, 2 MiB of Windows' own memory to describe it or 60 s by the clock. Its container is deleted after it; Core deletes at its start one that a computer that stopped left behind.

As built (M10 T10.7), a file that was read is a document as any other:
- **One way in** for all three: `delego_tools::documents::Documents` (`document add`, `inbox.read`) and the sync's `connectors::listing` give the file's bytes to `ReadsDocuments`, which only the engine implements (`apps/engine/src/reading.rs`). A file's ending chooses what it is: `.md`, `.txt`, `.csv` and `.json` are text, `.pdf`, `.docx` and `.xlsx` go to the reader, and nothing else is taken. Adding to the inbox reads the file to know that it can be read, and keeps nothing of it.
- **What is kept:** the original (`sources`), the answer the reader gave (`readings`, a third folder of the content store), and a row that joins them with the format, the reader's version and what was left out. The answer goes through `check` again whenever it is opened. The version, its reading and its passages are one transaction.
- **A passage has a place,** "page 3", "paragraph 12, under “Dispatch”" or "sheet “Servers”, rows 2 to 14", and the marks of text that is hard to see. Word gives a passage for each paragraph or row of a table, a PDF one for each block of text, Excel one for the rows that follow one another and look alike, up to 1,200 bytes. The search also finds a word that the end of a line cuts; of the next passage it takes only the end of that word. A row longer than that is cut at its cells and keeps its empty ones. A sheet's name or a title is said in quotation marks it cannot end.
- **It is read once.** The same bytes, format and reader's version take the reading already there. `document.read_again` reads anew, and makes a version only when the reading differs, in one transaction with its event.
- **Turns.** Core reads one file at a time and the worker two, each outside the async threads. All share the lock file `reading.lock`. A reading that Windows ended because much more was held on the whole computer is made once more with the lock held alone.
- **Not read now is no refusal.** A containment that could not be made, a crowded computer or a turn that did not come says nothing of the file: an added file is answered as "not now", and a sync ends there as incomplete and removes nothing. A file the reader refuses is skipped by a sync with its reason, and its document is removed (`NOT_READ`). It is read again when its bytes or the reader change; one on which the reader failed, also at a sync the person starts.
- **Measured** (release build, 1 Jan 2027): a contract of two pages is added in 0.2 s. The most a Word file may hold, 199,000 paragraphs, is added in 2.8 s, and another request waits at most 1.4 s for the database meanwhile.

---

## 6. Repository and crate layout

```text
delego/
├── AGENTS.md                  # the only instructions for AI coding assistants (ADR-027)
├── CLAUDE.md                  # one-line pointer to AGENTS.md
├── README.md
├── Cargo.toml                 # workspace, [workspace.lints], shared versions
├── clippy.toml                # disallowed socket types (network crates have their own)
├── deny.toml                  # cargo-deny: licences, advisories, sources, vendor SDK bans
├── apps/
│   ├── desktop/
│   │   ├── src/               # React + TypeScript
│   │   └── src-tauri/         # Tauri 2 shell (Rust)
│   ├── engine/                # delego-engine binary: core | worker | ctl
│   └── reader/                # delego-reader binary: reads one PDF, Word or Excel file, closed in (M10, ADR-037)
├── crates/
│   ├── delego-domain/         # ids, entities, statuses, errors — no I/O
│   ├── delego-protocol/       # IPC messages, framing, schema versions
│   ├── delego-client/         # the pipe client of ctl and the desktop: server check, frames, link
│   ├── delego-policy/         # pure decision function
│   ├── delego-ledger/         # operations, attempts, receipts, digests
│   ├── delego-storage/        # SQLite access, migrations, files
│   ├── delego-runtime/        # run engine, leases, budgets, completion
│   ├── delego-context/        # context builder, manifests
│   ├── delego-models/         # gateway, adapters, qualification
│   ├── delego-tools/          # dispatcher, tool registry, built-in tools
│   ├── delego-mcp/            # MCP client via rmcp, behind the dispatcher
│   ├── delego-skills/         # package import, validation, digests
│   ├── delego-memory/         # curated memory, provenance
│   ├── delego-retrieval/      # FTS, scoping, passage selection
│   ├── delego-artifacts/      # staging, hashing, promotion
│   ├── delego-secrets/        # credential-reference interface
│   ├── delego-win/            # the ONLY crate allowed `unsafe`: pipe ACLs, process identity, DPAPI
│   ├── delego-observability/  # tracing setup, redaction
│   ├── delego-package/        # update packages: the signed manifest and its check (M7 T7.7)
│   ├── delego-bundle/         # run bundles and delego-verify.exe (M7 T7.10)
│   └── delego-testkit/        # scripted model double, fake tools, failpoints
├── schemas/                   # generated JSON Schemas (do not hand-edit; protocol: schemas/protocol/v1/)
├── fuzz/                      # cargo-fuzz targets, standalone, NOT a workspace member (needs nightly)
├── migrations/                # numbered SQL files
├── skills/                    # first-party skill packages
├── fixtures/                  # recorded provider streams, documents
├── tools/
│   ├── fixture-recorder/      # standalone, NOT a workspace member, never built in CI (T0.10)
│   └── package-signer/        # delego-signer: the release key and package signing (M7 T7.7); never installed
├── tests/                     # architecture, recovery, security, conformance
├── config/                    # example configuration
└── docs/
```

### Dependency rules (enforced by an architecture test)

Workspace crates a crate may depend on; anything not listed is forbidden. External crates are governed by `dependencies.md`, `deny.toml` and the network rule below.

| Crate | May depend on (workspace) | Notes |
| --- | --- | --- |
| `delego-domain` | — | serde, uuid and small pure crates only; no I/O |
| `delego-protocol` | domain | IPC messages and framing; no I/O beyond byte buffers |
| `delego-policy` | domain | pure: no storage, HTTP, Tauri, MCP, providers, tokio, clock |
| `delego-storage` | domain | SQLite and managed files; stores decisions, never makes them |
| `delego-ledger` | domain, policy, storage | operation lifecycle, fences, receipts, event chain |
| `delego-secrets` | domain, win | credential references; never SQLite, never models |
| `delego-win` | domain | the only crate with `unsafe`; its `reader` module is the only code that starts `delego-reader`, and always closes it in (M10 T10.5, ADR-037) |
| `delego-client` | protocol, win | the pipe client of `ctl`, the worker and the desktop shell: the server check, the frames (Core uses them too), the shell's link to Core (T3.1) |
| `delego-observability` | domain | tracing and redaction; no remote export |
| `delego-package` | — | update packages (M7 T7.7): the signed manifest and the check of a package; reviewed independently like the security-critical crates |
| `delego-bundle` | domain | run bundles (M7 T7.10): their format, how they are written and checked, and the `delego-verify` executable; only the chain's hashing and RFC 8785 from Delego |
| `delego-signer` (`tools/package-signer`) | package, win | the developer's signer: the release key in Credential Manager; never part of Delego |
| `delego-skills` | domain, storage | import, validation, digests |
| `delego-memory` | domain, storage | |
| `delego-retrieval` | domain, storage | |
| `delego-artifacts` | domain, storage | |
| `delego-context` | domain, storage, skills, memory, retrieval, artifacts | builds context and manifests; never calls a model |
| `delego-models` | domain, secrets, observability | network crate; the only place vendor names may appear |
| `delego-mcp` | domain, secrets, observability; models (its egress client and SSE parser only: ADR-014 as amended at M5 T5.0, added at T5.11, checked by the architecture test) | network crate; called only by the dispatcher; no policy, ledger or storage; `rmcp`'s own HTTP backends are never used |
| `delego-tools` | domain, policy, ledger, storage, secrets, mcp, artifacts, retrieval, observability; skills (`skill.read` reads a pinned skill's own files through the store, M5 T5.13); models (its egress client only, decided 13 Nov 2026 at M4 T4.0, added with the first connector at T4.3, and checked by the architecture test) | network crate; the dispatcher; tool implementations private to the crate (retrieval since T2.14, for the built-in `workspace.search`); connectors use the model gateway's one reviewed egress client, never a second client |
| `delego-runtime` | domain, policy, ledger, storage, context, models, tools, artifacts, observability | no HTTP client of its own; reaches tools only through the dispatcher |
| `delego-testkit` | any | **only** in `[dev-dependencies]`, never a normal or build dependency |
| `delego-architecture-tests` (`tests/architecture`) | — | enforces this table; mirrors it in `DEPENDENCY_MATRIX` (change both together) |
| `apps/engine` | every crate above except testkit | roles `core`, `worker`, `ctl` |
| `apps/reader` | domain; win in its own tests only | opens files a stranger may have made (M10 T10.5, ADR-037): holds the parsers of PDF, Word and Excel files and nothing else of Delego; no other program holds such a parser |
| `apps/desktop/src-tauri` | client, protocol, win | client for the link to Core; win for the native windows of M3; no storage, policy, models, tools, secrets, runtime |

Test-support code never reaches a release build. `delego-testkit` appears only as a dev-dependency. Failpoint call sites, `ctl approval decide`, and the fake tools and scripted model a development worker can run exist only behind the `failpoints`, `dev-approvals` and `dev-fakes` features. The architecture test resolves the release feature set and fails if any of these features or the testkit is in it. (`dev-fakes`: decided by Silviu on 1 Nov 2026, T1.9, so the T1.8 happy path can be driven entirely through `ctl`.)

**Network.** Outbound requests and listening sockets exist only in `delego-models`, `delego-tools` (connector and tool adapters, OAuth listener) and `delego-mcp`. Depending on one of those three crates is allowed; that is their purpose. Enforcement:

1. The architecture test fails if any other workspace crate has an HTTP client crate as a **direct** external dependency.
2. A root `clippy.toml` lists socket types under `disallowed-types` (`std::net::{TcpStream, TcpListener, UdpSocket}` and their `tokio::net` equivalents) and DNS lookups under `disallowed-methods` (`std::net::ToSocketAddrs::to_socket_addrs`, `tokio::net::lookup_host`). The three network crates carry their own `clippy.toml` without that list; a crate's own file replaces the root one (verified at T0.3), so the architecture test fails if any other crate gets a `clippy.toml`. Tokio's `net` feature is needed for named pipes, so dependency checks alone cannot prove that no sockets are used.

**Vendors (ADR-027).** No vendor SDK crate anywhere (`deny.toml` bans), and no vendor's package among the window's npm packages (its `package-lock.json`). Vendor and product names in Rust source appear only under `crates/delego-models/`, and never in the window's source (`apps/desktop/index.html`, and the `.ts`, `.tsx` and `.css` files under `apps/desktop/src/`); the architecture test greps for them (Q20). The window's source names no connector's service either: it was scanned only from 8 Dec 2026, after a vendor name in a window test went unnoticed.

---

## 7. Domain vocabulary

| Term | Meaning |
| --- | --- |
| Workspace | Isolation unit for data, grants, memory and provider data policy |
| Task | Requested outcome with acceptance criteria, workspace and owner |
| Follow-up | A task that follows up a run of another task (a question about its work, a new instruction in the same conversation); the link (`task_links`, M3 T3.6b) is written with the task, names a run of the same workspace, never changes, and is in the new run's `run.created` event. A run's state shows the run it follows and its follow-ups |
| Run | One execution attempt of a task with pinned configuration |
| Step | A logical unit inside a run |
| Operation | One durable interaction with a model or a tool; has a stable id |
| Attempt | One physical try of an operation |
| Agent definition | Reusable behaviour, model selection and authority envelope |
| Skill | Reusable procedure and supporting assets; requests authority, never grants it |
| Tool | Typed executable primitive with a side-effect class |
| Connector | Integration mechanism that exposes tools (native, MCP, HTTP) |
| Application / Connection | External system type / one authenticated account or endpoint |
| Provider | A configured model endpoint speaking one protocol family |
| Model profile | Capabilities and qualification results for provider + model + protocol + adapter version |
| Workflow | Code-controlled sequence where order or invariants matter |
| Routine | A trigger that creates an ordinary task |
| Grant | Standing, scoped, expiring authority |
| Approval | One decision about one exact canonical action |
| Artifact | Immutable output version with provenance |
| Receipt | Durable evidence of an external operation's result |
| Taint | Monotonic marker that a run or datum incorporated untrusted input |

---

## 8. Runtime model

### 8.1 Status, waiting reason, phase

```text
Status (drives recovery):   QUEUED · ACTIVE · WAITING · SUCCEEDED · FAILED · CANCELLED · EXPIRED
Waiting reason:              APPROVAL · USER_INPUT · RETRY_DELAY · RECONCILIATION ·
                             MISSING_CAPABILITY · PROVIDER_UNAVAILABLE · CONNECTION_REQUIRED
Phase (display only):        PREPARING · RETRIEVING · PLANNING · ACTING · VERIFYING · FINALISING
```

```text
QUEUED ──claim lease──► ACTIVE ──needs approval/input/reconcile──► WAITING
   ▲                      │  │                                        │
   └──── safe retry ──────┘  └─ checks pass ─► SUCCEEDED              │
   ▲                         └─ fatal error ─► FAILED                 │
   └────────────────── authorised continuation ──────────────────────┘
Any non-terminal status ── cancel ──► CANCELLED ;  ── deadline ──► EXPIRED
```

Status determines recovery. Phase never does. Escalation is a handoff outcome recorded on a waiting or terminal run, not a status.

### 8.2 Pinning

At run start, pin: agent definition version, skill digests, tool versions and schema digests, provider id, model id, protocol family, adapter version, model profile version, limits and workspace configuration. Since M2 T2.8 the model part is real: a task names a provider and a model, Core checks both are enabled and records protocol, adapter version and profile version in `pinned_config_json`; the worker uses exactly that, and if the provider or model is disabled or no longer has the pinned versions the run waits with `PROVIDER_UNAVAILABLE`, checked before any model operation exists. Enabling a provider queues such runs again. Since T2.15 a run can pin a skill (`RunConfig.skill`: id, version, package digest and procedure text), so it follows exactly that version whatever is enabled later. Since M5 T5.3 a task names an agent (`config.agent.id`). Core pins that agent's latest active version (`RunConfig.agent`: id, version, name) and applies it before the skill pin:
- **Skill:** the agent's skill; a task naming another is refused.
- **Tools:** the agent's narrowing of the skill's; a task may narrow them further, never widen them.
- **Limits:** each one is the task's, at most the agent's.
- **Model:** the task's choice, else the agent's default.
- **Highest class:** the task's, at most the highest class of the run's tools.

A task from the desktop names an agent and carries choices only. Core refuses one that names no agent or sends `tools`, `system`, `max_class` or `skill`, and fills them from the agent and its skill (M5 T5.3, external audit F2; `security.md` §7). `ctl` still sends a whole configuration.

**Tools pinned** (fifth independent review, 28 Nov 2026). Core pins each tool of a new run as it is then (`RunConfig.tool_pins`: id, version, class, egress; an MCP tool's version is its reviewed digest). The dispatcher refuses a call to a tool that is no longer that one, under the same id, before any operation exists (`CallError::ToolChanged`, a `tool.refused` event). So a long run, or a run started again from the same task (a rework, a retry), never uses a re-reviewed tool or another server's tool. An MCP tool also acts only on its own server by id, not just by address. A run created before the pins existed is not concerned (`tool_pins` absent); a run Core pinned no tool for has an empty list, and every tool call of it is refused. Since the sixth independent review (29 Nov 2026), such a refusal (since the seventh, any refusal of a step that has an operation) never rewrites the operation the step already has: one that may have run keeps its outcome (UNKNOWN stays for the person), one waiting to run is closed as DENIED (`TOOL_CHANGED`), and its event keeps the refusal itself (`shown`, eighth independent review, 30 Nov 2026). A store that cannot be read while a call is checked refuses nothing: the drive fails and the run is driven again. Nor does one that cannot be read when the worker gathers a run's tools: a run that uses a tool server's tool is then not driven, so no such tool looks gone (ninth independent review). A cancelled one is still closed, since closing calls no tool (tenth independent review); one past its deadline is closed once the tools read again, as nothing of it runs meanwhile. Core likewise never takes such a store for "no tool server tools": a request that needs the tools (a task, a plan step, a routine's look, an approval's permission) is refused and can be sent again, so no task is made without the pin of its tool and no firing is refused for a tool that only looked gone (eleventh independent review). What only narrows or shows keeps working meanwhile, with this build's own tools: the approval queue, so each action can still be denied or approved, though it offers no permission for any question; the catalogue, and disabling a built-in tool (thirteenth independent review). A task that names no tool server's tool is made with this build's own tools, whatever the state of their record, and so is a routine's look at a routine that uses none (fifteenth independent review). Every error that may pass while a routine's due firing is decided (the store, the tool servers' tools or the inbox could not be read, an internal error making its task) is decided again at the next look: an on-time firing through its whole on-time window, then it is missed with that error (or late under `LATEST_ONCE`); a late firing for five minutes from when Core first met one as late (a sleep during them counts as waited), then it is refused with that error. When the error was that its agent could not be read, the routine is held either way (seventeenth and eighteenth independent reviews: every rule by the routine clock, and Core's memory holds only the errors, for the reasons shown). A schedule that can no longer be worked out holds the routine with the reason. A retry is made only within an hour of its time and before its routine comes due again, by the routine clock: past either, it is given up with the latest error it met, shown on its firing (`routine.retry_given_up`), and it is never set once its routine came due again (a run that failed while the routine was paused or held), whatever happened meanwhile (fourteenth to eighteenth independent reviews). The native confirmation and the window say so. The window shows each firing's reason and a held routine's. A call refused with no operation is recorded with what the model is told (`tool.refused`), and a later drive tells it the same without sending it (`ledger::refusal_for`). Record the policy version with every decision. Revocations stay live and are checked before every external effect.

### 8.3 Consequential action protocol

1. The model proposes a structured tool call.
2. The worker validates it against the pinned tool schema.
3. The worker canonicalises the arguments (RFC 8785) and computes the action digest: SHA-256 over the RFC 8785 serialisation of one object
   `{ "d": "delego.action.v1", "tool_id": …, "tool_version": …, "schema_digest": …, "connection_id": …, "args": <arguments>, "artifacts": [<referenced artifact hashes, sorted>] }`.
   One canonical object makes field boundaries unambiguous; concatenated fields do not (`"ab"+"c"` and `"a"+"bc"` give the same bytes). The `d` tag keeps this digest apart from every other hash Delego computes. Arguments follow the safe-number rule below.
4. Operation intent is committed: operation id, digest, status `PROPOSED`, with the matching event, in one transaction.
5. Policy evaluates the exact action. The decision and policy version are recorded.
6. `Deny` → the operation is closed as denied; the run decides what to do next (it cannot retry the same digest).
7. `RequireApproval` → the run becomes WAITING(APPROVAL). The UI shows action, account, destination, data and artifact hash.
8. The approval is stored against the digest, with expiry.
9. Immediately before dispatch, policy runs again; revocations, expiry and budgets are rechecked.
10. The approval is consumed atomically with the transition to `DISPATCHING`. A grant the decision relied on is checked again in that same transaction: one revoked or expired since step 9 is not used (M5 T5.15).
11. The credential reference is resolved inside the dispatcher, never in model context.
12. The request is sent with an idempotency key when the target supports one.
13. The receipt (or the error classification) is committed.
14. The result returns to the run as untrusted data; taint is updated.
15. Completion criteria are checked by code.

An edited action has a new digest and therefore needs a new approval. No database transaction is held open across a network call.

**Safe numbers.** RFC 8785 serialises numbers as IEEE-754 doubles. Integers beyond ±(2^53 − 1) lose precision, so two different values could share a digest. Tool schemas carry large identifiers as strings and money amounts as decimal strings. Argument validation rejects numbers outside the safe-integer range, and non-finite values, before canonicalisation.

**Built-in tools** (as built, M2 T2.14, `delego_tools::builtin`), registered in every worker: `workspace.search` (R1, local; the scoped search of §13.4, at most 20 hits within 4,000 estimated tokens), `source.read` (R1, local; one source of the run's scope from a passage on, at most 16 KiB a call, `next` continues it), `inbox.read` (R1, local; a `.md`, `.txt`, `.csv` or `.json` file of at most 1 MiB, or since M10 T10.7 a `.pdf`, `.docx` or `.xlsx` file of at most 16 MiB (§5.9), that the user added to `<data directory>\inbox` (since T3.9 from the desktop's "Add to the inbox…" or `ctl inbox add`, §10.1), ingested as an untrusted `INTERNAL` source, so searchable afterwards, and answered like `source.read`; since M10 T10.7 both, and the search, give beside a passage of such a file its place and its marks, and beside the document what was left out and the original's SHA-256) and `artifact.write` (R2, local; a version of a Delego-managed artifact, at most 1,000,000 characters, in the run's workspace, tainted when the run is). The dispatcher gives each call the run's workspace, data class and taint (`ToolRun`), never the arguments: a tool cannot be pointed at another workspace or above the run's data class, and secret data is never read. `inbox.read` and `artifact.write` name their destination (`name`, `path`), which goes through the path rules of §11.2; a refused name is a definite failure, recorded with the tool's reason, which the model gets back (at most 500 characters, never a secret) so it can correct the call. Their blocking work runs off the async threads, so the dispatcher's time limit holds; a call that outlives it is UNKNOWN and is re-sent with the same key, which records nothing twice (an unchanged artifact gets no new version, an unchanged file no new source version). Every successful call's receipt is the payload of its `operation.succeeded` event, so an artifact's id, version and hash are in the run's hash chain. Since M6 T6.2 also `artifact.read` (R1, local): one exact version of an artifact of the run's workspace, named by its id, at most 16 KiB a call with `next`. Its class is the class of the run that wrote it, and one above the run's class, or one whose class Delego cannot tell, is refused as "an output you may not read". The W1 external source is a file the user adds (Silviu's choice, 2 Nov 2026); fetching a URL needs a shared egress client and is not built.

**MCP tools** (as built, M5 T5.11, `delego_tools::mcp`, `security.md` §10): each tool the person approved on an active tool server, `mcp.<server>.<tool>`, operation `call`, registered by the worker for every run. Its class, egress, closed schema and description come from the review; its version is the approved digest. Core pins the server as the run's connection for it (destination: the server's address; no credential, so `ConnectionBinding::credential` is optional). Each call first checks that the server still lists the tool as reviewed, through `delego-mcp` over the egress client.

### 8.3.1 Status transition tables

Implemented in `delego-domain` (`RunStatus::check_transition`, `OperationStatus::check_transition`) and tested over every pair of statuses. Anything not listed is rejected.

| Run | Allowed next status |
| --- | --- |
| QUEUED | ACTIVE (lease claimed), CANCELLED, EXPIRED |
| ACTIVE | WAITING, QUEUED (safe retry), SUCCEEDED (code checks passed), FAILED, CANCELLED, EXPIRED |
| WAITING | QUEUED (authorised continuation), CANCELLED, EXPIRED |
| SUCCEEDED, FAILED, CANCELLED, EXPIRED | none (terminal) |

| Operation | Allowed next status |
| --- | --- |
| PROPOSED | DENIED, AWAITING_APPROVAL, DISPATCHING (policy allowed), CANCELLED (run cancelled) |
| AWAITING_APPROVAL | DISPATCHING (approval consumed in the same transaction), DENIED (denied, expired or revoked), CANCELLED (run cancelled) |
| DISPATCHING | SUCCEEDED (receipt), FAILED (definite failure), UNKNOWN (ambiguous outcome), AWAITING_ACCOUNT (definite: nothing happened, and the account must be fixed; ADR-033) |
| AWAITING_ACCOUNT | PROPOSED (the person entered a new token: authority is decided again), FAILED (the account was removed or changed), CANCELLED (run cancelled) |
| UNKNOWN | SUCCEEDED, FAILED (outcome established by reconciliation) |
| DENIED, CANCELLED, SUCCEEDED, FAILED | none (terminal) |

Retries of a dispatching operation are new attempts of the same operation; the operation stays DISPATCHING. UNKNOWN never returns to DISPATCHING. An operation that waits for its account (ADR-033, M5 T5.1) has no open attempt. It goes back to PROPOSED only when the person enters a new token for that account. The policy then decides again, and the approval consumed by the first attempt is never reused. A DISPATCHING operation always has exactly one open attempt: a retry closes one attempt and opens the next in the same transaction (T1.7). So after a crash, an open attempt means the outcome is unknown, and the operation becomes UNKNOWN; there is no in-between state to guess about.

Decided by Silviu on 1 Nov 2026 (the open questions of T0.4):

1. **Cancellation.** An operation that was never dispatched closes as CANCELLED when its run is cancelled, never as DENIED, so the audit trail does not show a cancellation as a refusal. Dispatched operations are not cancelled; their outcome is still recorded (§8.8).
2. **Reconciliation outcome.** Reconciliation ends in SUCCEEDED or FAILED directly. That the outcome was once uncertain stays visible in the events (DISPATCHING → UNKNOWN → …) and in the attempts.
3. **Re-sending.** For a tool that honours idempotency keys, re-sending with the same key is a reconciliation step: the operation stays UNKNOWN until the response establishes the outcome. UNKNOWN → DISPATCHING never exists, so "no blind retry" has no exception.

**Accounts in a run** (M4 T4.4). A task names, for a tool, only an account (`config.connections.<tool>.connection_id`); when Core creates the run it checks the account is active and of the workspace, binds a connector's tool only to an account of that connector, and pins the account's token name and destination from its record, refusing a task that names another token or destination. The dispatcher honours an account binding only while that account is active with the pinned token name and destination (`account_unavailable` otherwise), so a removed account, or another one added later under the same name, is never used. A task may hand its run one artifact version (`config.handover.artifact_id`): Core checks it is of the workspace, pins its path, version and SHA-256, and tells the run in a line of its system text; `ctl run show` shows the pinned accounts and hand-over.

**Tools that act on an account** (M4 T4.3). A tool bound to an account and without a destination argument acts on the account's one destination: the dispatcher gives that destination to the policy, to the approval and to the tool alike (`ToolInvocation::destination`), so the model can name neither the destination nor, for the repository connector, the path. Every tool also gets the artifacts the digest binds (`ToolInvocation::artifacts`), and `Tool::query` gets the same invocation as `Tool::invoke` (credential, destination, artifacts, idempotency key), so a tool can look its effect up where it would have made it. The first such tool is `repository.publish` (R3, `delego_tools::connectors`): one artifact version as a new file `delego/<operation key>/<file name>` of the account's repository; a 4xx refusal is definite, a rate limit transient (retried with the same path), a timeout, a lost connection or a server error after sending ambiguous (UNKNOWN), and a 422 for a path that exists is looked up, never overwritten; reconciliation reads the path (the same bytes: it happened; nothing, in a repository the token can see: it did not; anything else: still unknown).

### 8.4 Exactly-once

Delego does not promise exactly-once effects on arbitrary external APIs. It provides durable intent, stable operation ids, idempotency keys where supported, stored receipts, reconciliation and an explicit `UNKNOWN` outcome. A non-idempotent action with an unknown outcome that cannot be queried safely stops the run in WAITING(RECONCILIATION). Delego does not guess and does not retry blindly.

### 8.5 Recovery

| Interruption point | Behaviour |
| --- | --- |
| Before intent commit | Nothing happened; prepare again |
| Intent committed, not dispatched | Reuse the same operation id; never create a new one for the same step |
| Dispatched, response lost | Outcome `UNKNOWN`; query by request id or idempotency key, else wait for reconciliation |
| Receipt committed, step not advanced | Replay returns the stored receipt; no second dispatch |
| Approval pending | Reload the same proposal; check expiry and authority before continuing |
| Worker crash or lease expiry | New lease with a higher fencing token; the stale worker's writes are rejected |
| Core crash | SQLite is authoritative; Core rebuilds schedules and clients reconnect |
| Desktop crash | Runs continue; UI rebuilds from snapshot plus events |
| Reboot | Runs reconstructed from durable state |
| Sleep / hibernate | No assumption about elapsed time; timers are recomputed from wall clock and stored instants |
| Skill or schema changed during pause | The run keeps its pinned version unless explicitly migrated or restarted |
| Model call lost | Bounded retry; duplicate inference cost is accepted |

### 8.6 Leases and fencing

A worker claims a run with `UPDATE runs SET lease_owner=?, lease_expires_at=?, fence=fence+1 WHERE id=? AND (lease_owner IS NULL OR lease_expires_at < now)`. Every ledger write includes the fence it was claimed with and is rejected if the stored fence is higher. A worker renews its lease well before expiry; if renewal fails it stops dispatching new operations. Fencing cannot undo a request already accepted by an external system; that is what reconciliation is for.

As built (M5 T5.15, external audit F1). The engine renews the lease at the start of every step and, while a model call or a tool call is awaited, every third of the lease (`Engine::keeping_lease`). So a call longer than the lease keeps it: one claim, no `LeaseLost`.
- A renewal that finds the lease lost stops renewing.
- The call is still awaited to its end, since dropping it could leave an effect half done. Its result is written only if the fence still holds.
- The next step's renewal then stops the run before any new dispatch.

Tests: `crates/delego-runtime/tests/engine.rs` (`a_model_call_longer_than_the_lease_keeps_it`, `a_tool_call_longer_than_the_lease_keeps_it`, `a_lease_lost_during_a_call_stops_the_run_before_any_new_dispatch`).

### 8.7 Budgets

Per run: model calls, tool calls, wall-clock time, output tokens per call, total tokens, monetary estimate, retries per operation. Enforced at dispatch, not only checked afterwards. A run has no budget of concurrent operations: it does its operations one after another, each step waiting for its result. How many runs work at once is the worker's limit, four (§5.3, M5 T5.19; Silviu, 21 Nov 2026); M6's parallel steps are separate runs under it. Cost has three states: `ESTIMATED`, `PROVIDER_REPORTED`, `SETTLED`. Local models have zero monetary cost but still have time and token budgets.

### 8.8 Cancellation

Durable flag first, then status. The flag is never withdrawn once set: the store refuses any write that would clear it, an UPDATE, a REPLACE of the run or its DELETE, and a run's id and rowid never change, so no other run can take a cancelled run's place (migrations 0024 to 0027, eleventh to fourteenth independent reviews, 30 Nov 2026), as the worker closes a cancelled run even with tools it could not read. Prevents new dispatches. Operations that were never dispatched (PROPOSED, AWAITING_APPROVAL) close as CANCELLED (§8.3.1). Does not claim to undo completed effects. The cancellation result lists completed effects, unknown outcomes and any compensations that would need separate approval.

### 8.9 Completion

"Done" from a model has no authority. Code checks: output schema, required artifacts and their hashes, evidence requirements, required receipts, no unresolved operations, acceptance criteria. Partial success is reported as partial, never as success.

---

## 9. Core data model (sketch for M1)

Column lists are indicative; the migration files are authoritative once written. All ids are UUIDv7 (time-ordered). All timestamps are UTC, stored as integer milliseconds.

| Table | Key columns |
| --- | --- |
| `workspaces` | id, name, data_policy_id, created_at |
| `tasks` | id, workspace_id, owner, goal, acceptance_json, created_at |
| `runs` | id, task_id, status, waiting_reason, phase, pinned_config_json, taint, lease_owner, lease_expires_at, fence, cancel_requested, deadline_at |
| `operations` | id, run_id, step_key, kind (model/tool), digest, status (PROPOSED/DENIED/AWAITING_APPROVAL/DISPATCHING/SUCCEEDED/FAILED/UNKNOWN/CANCELLED), idempotency_key, receipt_ref |
| `attempts` | id, operation_id, n, started_at, ended_at, outcome, error_class |
| `events` | gseq (global, `INTEGER PRIMARY KEY`), id, stream_id (a run id, or a workspace id for events not tied to a run), seq, kind, schema_version, causation_id, correlation_id, payload_ref, payload_hash, prev_hash, hash, created_at — unique (stream_id, seq); written in the same transaction as the state change |
| `approvals` | id, operation_id, digest, policy_version, decision, approver, expires_at, consumed_at |
| `grants` | id, workspace_id, tool_id, operation, connection_id, destination, param_bounds_json, data_class, expires_at, revoked_at |
| `artifacts` | id, workspace_id, run_id, version, sha256, media_type, taint, path_id, created_at |
| `payloads` | id (the id of the event that carries it), sha256, media_type, body, created_at — policy decisions and receipts; the event keeps `payload_hash` after the payload expires (M1 T1.7) |
| `sources` | id, workspace_id, version, sha256, origin, fetched_at, taint |
| `memory_items` | id, workspace_id, statement, value_json, origin (user/model), source_refs, status, superseded_by, expires_at |
| `providers` | id, protocol, base_url, locality (local/lan/remote), credential_ref, enabled, removed_at (M5 T5.20: a removed provider is gone for use and its id is never taken again; the row stays for the history) |
| `data_policies` | workspace_id, policy_json (data class → allowed localities; absent: the defaults of `security.md` §9) |
| `model_profiles` | id, provider_id, model_id, adapter_version, capabilities_json, qualified_at, qualification_report_ref |
| `agents` | id (`delego/<name>` for a first-party agent, else a UUIDv7), version, workspace_id, name, role, purpose, skill_id, tools_json (a narrowing of the skill's tools, or NULL for all), model_json (a default model, or NULL), budgets_json, first_party, created_at, retired_at — M5 T5.3; a row is one version and never changes, a change is a new version, retiring marks every version |
| `accounts` (connections) | id (a `ConnectionId`), workspace_id, name, connector, destination, credential_ref (always `delego/account/<name>`), created_at, removed_at — M4 T4.2 |
| `tool_servers` (connections) | id (a `ConnectionId`), workspace_id, name (the person's, part of tool ids `mcp.<server>.<tool>`), url, locality, label (the server's own name, a label only), protocol_version, created_at, checked_at, removed_at — M5 T5.11 |
| `server_tools` | server_id, name, description, input_schema_json, annotations_json (the server's text, kept as data), digest, listed, listed_at, decision (UNREVIEWED, APPROVED, REFUSED), approved_digest, class, egress, approved_schema_json, approved_description, reviewed_at — M5 T5.11; CHANGED and GONE are derived when read, never stored |
| `skills` | id, version, digest, state (imported/validated/enabled/deprecated/revoked), provenance_json |
| `routines`, `routine_firings` | routine version, trigger, timezone, envelope; firings unique (routine_version, scheduled_instant) (M5 T5.9, §14) |
| `plan_notes`, `plan_moves`, `plan_issues` | a plan run's notes (M6 T6.3) and its coordinator's moves and the issues they found (M6 T6.4), each with the step and run that made it and its idempotency key |
| `plans`, `plan_runs`, `plan_run_steps` | plan id, version, name, steps_json (key, agent and version, task, waits_for, inputs, owned outputs), limits_json; a plan run of one version (RUNNING, WAITING, STOPPED, SUCCEEDED), who approved it, its deadline; each step's status, its task (once), whether it may act outside Delego, the exact versions of what it owns — M6 T6.1, ADR-034; a plan run's events are on its own stream |
| `context_manifests` | id, operation_id, items_json, truncation_json |

There is no separate outbox table. The events table lives in the same database as the state it describes and is written in the same transaction, so it already is the outbox. Clients read it by `gseq`.

---

## 10. IPC

### 10.1 WebView ↔ Tauri shell

A small, explicitly listed set of Tauri commands and events. The WebView never receives API keys, tokens, database handles or arbitrary filesystem paths. The Tauri capability file grants only what those commands need; no filesystem, shell or HTTP plugin is enabled for the WebView.

Since T3.2: one command per protocol request the screens need (`health`, `task_submit`, `run_get`, `run_cancel`, `run_check`, `run_list` and `run_watch` since T3.3, `approval_list`, `events_verify`, the provider, model and skill commands, `data_policy_get`, `data_policy_set`; the list is `apps/desktop/src-tauri/src/command_names.rs`). Each takes one JSON object, `args`, and goes through `delego_client::shell`: the command must be listed; the arguments must parse as that command's protocol body (unknown fields and wrong types rejected); ids, names and references are 1–256 printable ASCII characters, URLs at most 2048, a goal at most 8000 characters without control characters other than line breaks and tabs; the message is at most 64 KiB. Only then is it sent, and only an answer of the expected kind, or Core's typed error, reaches the WebView. The app lists its commands in `build.rs` (`AppManifest::commands`), so Tauri rejects every command no capability grants; the capability grants exactly `allow-<command>` for these, to the main window, for local content only, and no Tauri core permission or plugin. `run_watch` also takes the channel its events go to (§10.4). `task_brief` (T3.6b) takes a task exactly as `task_submit` does and answers with its brief: Core resolves it with the same function `task.submit` uses (skill, model pin, caps, acceptance), then reports the data policy's localities for its data class, where its model calls' context may go (`decide_inference`, as the worker asks it), and for each tool of the envelope the policy decision for a call with no destination yet, for an untainted and a tainted run (`decide`, as the dispatcher asks it); a task Core would refuse gets the same error; nothing is created, recorded or called (`apps/engine/src/brief.rs`). `document_list` and `tool_list` (T3.7) list the workspace's documents (each once, at its latest version, by file name only: class, version, passages, size, whether it came through the inbox) and the tool catalogue (each tool of this build with its operation, class, egress, idempotence, origin, argument schema, the skills of validated packages that request it, and its use from the record: calls proposed, allowed to run, asked about, refused; read-only, `apps/engine/src/catalogue.rs`). `document_choose` and `skill_choose` (T3.7) add a document or import a skill from a file or folder the person chooses in the shell's Windows dialog; the WebView never names a path (security.md §7). `inbox_choose` (T3.9) adds a file to the inbox the same way: the WebView gives nothing, the shell shows the dialog ("Delego: add a file to the inbox") and sends Core `inbox.add` with the chosen path; Core copies the file into `<data directory>\inbox` only if `inbox.read` would read it (`.md`, `.txt`, `.csv` or `.json`, at most 1 MiB, UTF-8, a name the path rules accept, no reparse point on the way), through a staging file and one rename, and answers with its name, size, hash and whether it was `ADDED`, `REPLACED` or `UNCHANGED`; a change is a workspace event (`inbox.file_added`, the name and hash, never the folder). The file stays external content: it is ingested, untrusted, only when a run reads it. `provider_list` also gives each model its latest qualification per capability (level, passed, runs, identity) and a paused full qualification (calls done of planned, started, continue until), read without discarding anything; `skill_list` gives a validated package's description, requested tools, required capabilities and limits. `watchlist_get` and `watchlist_set` (T3.6b) read and replace the workspace's watchlist (`watchlists`, migration 0010): at most 50 items of a known kind (`run`, `artifact`, `skill`, `document`, `model`, `provider`, `agent`) with plain ids, none twice; a display preference that grants nothing, so it is not an event on the chain. `run_list` gives each run its phase, the kind and time of its latest event, its model and tool operations so far, the limits it was pinned with, its skill and the run it follows (T3.6b). `run_answer` (T3.6b) takes a run id, the `step_key` of the question the run waits on (`run.waiting` with reason `USER_INPUT`) and the person's answer, under the goal's text rule; Core accepts it only for that question and only while the run waits on it (`ledger::provide_input`), records it as `run.input_provided` and wakes the worker. An answer approves nothing. `approval_decide` (T3.4) takes an approval id and approve or deny; approve goes through the native confirmation (security.md §5.3). `artifact_list`, `artifact_get` and `passage_get` (T3.6) read the latest artifacts, an artifact's content (read back and checked against its hash) and the passage a citation names; secret data is refused. Before any answer or event reaches the WebView, `delego_client::shell::for_webview` removes provider state sealed for this machine (`opaque_sealed`) and replaces every `file:` origin by the file's name, so the WebView receives no file system path. `key_enter` (T3.8) takes only a provider id: the shell reads the provider's record from Core (`provider.get`, which `ctl provider show <id>` also sends), asks for the key in the Windows credential prompt, checks its shape and stores it in Credential Manager under the provider's `delego/provider/<name>`; the answer (`key.stored`) names the provider and the credential, and the key crosses neither the WebView nor the pipe (security.md §6, §7). Not on this surface: naming a file (T3.7), typing a key into the WebView (T3.8). Since M5 T5.16, `provider_add`, `data_policy_set` and `account_add` go through `shell::change`. A change that widens where data may go is completed only in the native confirmation, which shows the exact change (security.md §5.3 item 6, ADR-012 amendment). Since M5 T5.6, `table_save_csv` takes only an artifact's id: the shell reads the table from Core, asks where in the Windows save dialog, writes the CSV copy itself and answers with the file's name (security.md §7).

### 10.2 Shell / ctl ↔ Core: named pipe

- Pipe name per user: `\\.\pipe\delego-<user-SID>-<random>`, the random part generated once and stored in the user's profile, so other users can neither guess nor squat it.
- Server security: explicit DACL granting access to the current user's SID only, remote clients rejected, first-instance flag set, network logons denied. Hardening details and the tests that prove them: `security.md` §6.
- Client verifies the server: first that the server process runs as the current user (token user SID), then that the process id behind the pipe resolves to `delego-engine.exe` in the installed location, with a valid signature in release builds. Every client does it through `delego-client` (T3.1): `ctl` and the worker expect their own executable, the shell the `delego-engine.exe` beside it.
- Server verifies the client: process id resolves to `Delego.exe` or `delego-engine.exe` in the installed location; in development builds, the workspace `target/` directory. This guards against accidental clients; it is not a boundary against same-user code, which can start the real executable (that is why approvals need the native confirmation, ADR-012).
- Framing: 4-byte little-endian length prefix, then UTF-8 JSON. Maximum message size 4 MiB; larger payloads are passed by artifact or source id.
- Envelope: `{ "v": 1, "id": "<uuid>", "corr": "<uuid>", "kind": "<name>", "body": { … } }`. Unknown `v` or `kind` is rejected with a typed error. Every body is validated against its generated schema.
- Commands that change state are idempotent by request id: Core stores recent request ids and returns the earlier result for a repeat.

### 10.3 Core ↔ Worker

SQLite is the source of truth; the pipe only carries wake-ups, cancellation notices, health and shutdown. Losing the pipe never corrupts execution state.

### 10.4 Events to the UI

Clients subscribe with their last seen global sequence (`gseq`). Core replays from the events table, then streams. Core learns about commits made by the worker from a wake-up message on the worker pipe; as a fallback it polls `PRAGMA data_version`, which changes when another connection commits (verify the exact semantics at T1.2). If retention removed old events, the client fetches a snapshot. Token deltas may be ephemeral; approvals, receipts and terminal states never are.

In the desktop (T3.3): `run.list` gives every unfinished run, however old, and the 20 latest finished ones, so a window that opens finds the runs still going. The shell's `run_watch` (`delego_client::shell::watch`) asks Core for a run's events after a `gseq` and passes each batch to the WebView through a Tauri channel, in order; when the pipe breaks it says `link.lost`, reconnects through the link (which starts Core again if it stopped), says `link.resumed` and asks again after the last event it passed on, so none is lost or passed on twice (it stops after ten losses in a row without an event, so a broken Core cannot make it spin). Core ends a watch only when the run has finished and no worker holds it: the worker records the end, then releases its lease in a transaction of its own (`run.lease_released`), so a watch ended at the terminal state alone could miss that last event (seen at T3.5, under load); an expired lease counts as released, since no worker claims a finished run again. The window keeps nothing between openings: for each run it asks the state (`run_get`), the pending approvals and every event from the first, and shows a run as finished only when Core says so.

---

## 11. Persistence

### 11.1 SQLite

One database on a local disk, WAL mode, foreign keys on, short transactions, versioned SQL migrations, a backup before any destructive migration. A state change and its event are committed together. Never on a network filesystem. No ORM becomes the business model; queries are explicit SQL.

Migrations, as built (M7 T7.5, `apps/engine/src/migration.rs`, `delego_storage::pending_migrations`):
- **Backed up first.** Before Core opens a database whose schema is older than the build's, it learns so without changing anything (`pending_migrations`, which also refuses a newer database and a changed history). Then it backs the database up as the older build left it: a backup of the kind `BEFORE_MIGRATION` in `<data folder>\backups` (§11.4), copied from the file with `VACUUM INTO` (`delego_storage::snapshot`), since opening it through `Database::open` would migrate it first.
- **A backup that fails stops the start.** Nothing is migrated, Core does not start, and its reason says why (for a full disk: free some space, then start again). The partial folder is removed.
- **Handed to the start that migrates.** `migration.json` in the data folder names the backup once it is complete. A start cut off after the backup, or whose migration failed, leaves it there. The next start uses that same backup, if it still verifies and the database has not changed since: the same schema version and the same head of every event stream. So starting again and again never fills the disk with backups. A backup that no longer stands for the database is left in its folder, and a new one is made.
- **A migration that fails changes nothing.** All pending migrations run in one transaction, with the foreign keys checked before the commit. Core does not start, and its reason names the backup, which is kept.
- **Recorded once migrated.** The backup's row in `backups` (a database older than migration 32 has no such table yet) and `workspace.migrated` in the workspace's stream, with the backup's id and both schema versions, each once. Then `migration.json` is removed, and the backups made before a change are rotated (the newest 3 kept).
- **An older Delego on a newer database** is refused, as always (`NewerSchema`). Its reason names the newest backup made before a migration whose database this build can open, to restore into an empty data folder (§11.4, "Restore") if the person wants to go back.
- **The window says why.** The shell writes the standard error of the Core it starts to `<data folder>\logs\core-start.txt`. When that Core stops before it answers, the link says so at once, with the last line Core wrote, instead of waiting its 30 seconds; the window shows it under "Engine not connected", with "Try again". Core holds its pipe before it opens its database, so the link may reach it and send its request just before it stops: then the broken connection carries the same reason, once that Core has ended, still as a broken connection, as the request was sent (found by `ci/check-all.sh` in M7 T7.14).
- **Tests.** `apps/engine/tests/migration.rs` (gate Q16's part `q16_*`): a database at migration 31, made by undoing migrations 33 and 32 (since M7 T7.9) and checked against one built from the migration files, is backed up and then migrated; its runs and pending approval are unchanged, and the approval still runs its one effect for its digest; a migration made to fail leaves the database byte for byte and its backup unchanged, and a second start uses that same backup; a full disk, simulated by the failpoint `backup.copying`, stops the start with the reason; an older Delego names the backup to go back to. `crates/delego-storage/tests/storage.rs` (`pending_migrations`, `snapshot`); the recovery suite (`q16_core_killed_after_its_backup_before_migrating_migrates_behind_that_backup_next_time`, failpoint `migration.backed_up`); `apps/engine/tests/link.rs` (`q16_the_shell_says_why_the_core_it_started_did_not_start`, and `q16_the_shell_says_why_when_core_stopped_after_the_link_connected` with a failpoint that holds Core between its pipe and its database).

Core and worker are separate processes and **both write**. Core writes tasks, approvals, grants and configuration; the worker writes the ledger, events and receipts. Each process has one writer connection behind a dedicated thread; readers use separate connections. Every write transaction starts with `BEGIN IMMEDIATE`. In WAL mode a deferred transaction that reads first and then writes can fail with `SQLITE_BUSY` even with a busy timeout, if the other process committed in between. The only correct response is to retry the whole transaction, so the write lock is taken up front instead. Contention between the two processes is tested (`database busy` in §19).

### 11.2 Managed files

```text
%LOCALAPPDATA%\Delego\
├── data\delego.db
├── artifacts\   (content-addressed: sha256 prefix directories)
├── sources\
├── skills\
├── cache\
├── logs\
└── backups\
```

Files are addressed by id or hash, never by a path a model supplied. Path handling rejects `..`, absolute paths, alternate data streams, device names and reparse points.

As built (M2 T2.12, `delego_storage::paths` since T2.15, re-exported as `delego_artifacts::paths`): logical names (an artifact's `path_id`, a document's name inside a folder the user chose) are refused when empty or over-long, with an empty, `.` or `..` component, absolute, drive-relative, UNC or device (`\\?\`, `\\.\`), with `:` (alternate data streams), with a Windows device name in any component (also with an extension, `COM¹`–`COM³` included), ending in a dot or space (Windows drops them, so two names would mean one file), or with a character Windows forbids; `\` is accepted and stored as `/`. On the filesystem no component on the way may be a reparse point (symbolic link, junction, mount point). For now the content folders live under the data directory (`data\artifacts`, `data\sources`, `data\staging`).

### 11.3 Artifacts

`staging → hash → validate → atomic rename → database row`. The database never references incomplete bytes. Orphans are reconciled at start-up.

As built (T2.12, `delego_artifacts::store`): artifacts, sources and since M10 T10.7 the readings of sources (§5.9) share one content store, by SHA-256 (`artifacts\<aa>\<hash>`, `sources\<aa>\<hash>`, `readings\<aa>\<hash>`), at most 64 MiB each. Bytes are written and flushed in `staging\`, hashed while written, checked (media type, path rules), moved into place with one rename (identical bytes already in place are kept, the staged copy removed), and only then is the row written. An artifact's version counts per `path_id`; a source gets a new version only when its content changes (`sources`, migration 0005). Core reconciles before the worker starts: staging files are removed, content files no row refers to are removed, and rows whose bytes are missing or changed are reported, never repaired silently. A tool that sends artifacts lists the arguments naming them (`artifact_arguments`); the dispatcher resolves each in the run's workspace only, and their hashes enter the action digest and the approval subject, so an approval binds the exact bytes (M2 lesson 7).

### 11.4 Backup

A backup is a consistent set: SQLite online backup of the database, plus the referenced sources, their readings, artifacts and skill packages, plus a manifest with hashes. Secrets are not included; a restore may require signing in again. Opaque provider state (`model-gateway.md` §7) is encrypted with a key bound to the user and machine (DPAPI). After a restore on another machine or account it cannot be decrypted, and the affected runs continue in a new model segment. A backup feature is not done until a restore on a clean machine passes Q15.

Decided (Silviu, 7 Dec 2026, M7 T7.0):
- **Automatic backups.** One every day and one before every update and migration, in the data folder. The last 7 daily backups are kept.
- **"Back up to…".** It writes a backup to a folder the person chooses.
- **Not encrypted**, like the database itself. The window says that a copy outside the data folder holds the documents in clear.

As built (M7 T7.3, `apps/engine/src/backup.rs`, migration 0032):
- **What a backup holds.** A folder with:
  - `delego.db`: the database at one instant, copied by SQLite's `VACUUM INTO` (`Database::snapshot_into`), which needs no new `rusqlite` feature. It runs on a connection of its own with no transaction open, and its output is one consistent snapshot. The writer goes on meanwhile. The copy is then set to a rollback journal, so reading it later leaves nothing beside it.
  - The artifacts and sources that copy's rows refer to, under the names they have in the data folder (`artifacts/<aa>/<sha256>`, `sources/<aa>/<sha256>`). Skill packages are rows of the database (`skill_files`), so the copy holds them.
  - `manifest.json` (`delego-backup/1`): each file's SHA-256 and size, the schema version, Delego's version, the backup's id, kind and time, and the head of every event stream (its last `seq` and hash), as the copy has them.
- **What it never holds.** Keys and tokens live in Credential Manager, never in the data folder, and a backup reads only the data folder. The inbox folder is the person's own files and is not copied; what a run read from it is a source, so the backup has it. Gate Q15's part `q15_a_backup_holds_no_secret` stores a test token, uses it in a run and searches every byte of two backups for it.
- **Made while work goes on.**
  - Content files never change once written, so they are copied after the database. Each is hashed as it is copied, and must hash to its name, or no backup is made.
  - The copy holds the content store's lock (`content.lock`, shared; `ContentStore::hold_for_copy`). Start-up reconciliation and retention's sweep (T7.9, §18) delete only under the same lock, exclusive (`hold_for_delete`). So no file the copy refers to is deleted before the backup has copied it.
  - The folder is written as `.partial-<name>` and renamed to `delego-backup-<UTC time>-<kind>-<id>` only after its manifest, written last and synced, is on disk. A backup cut off by a crash never looks complete. The next backup removes the `.partial-` folders in the data folder's `backups`.
  - Core makes one backup at a time, on a blocking thread, so it goes on serving meanwhile.
- **When.**
  - Daily: Core's scheduler looks every second. A daily backup is due when the newest one, or before the first the workspace itself, is more than 24 hours old. A failed one is tried again after an hour, and Settings shows why it failed.
  - On request: "Back up now", or `ctl backup now`.
  - Before a migration (T7.5): Core backs up a database an older build left before it migrates it (§11.1, "Migrations, as built").
  - Before an update (T7.8): Core makes it once the person confirmed the update, before it stops for the installer (§5.1, "Updates from a file").
  - A development build reads the backups' time from `dev-backup-clock` in the data folder, a clock of its own, so a test can move a day ahead.
- **Kept.**
  - In `<data folder>\backups`, the newest 7 daily and requested backups, and apart from them the newest 3 made before an update or a migration.
  - Older ones are removed when a backup is made, only if their folder is directly in `backups` and named by Delego. Their row stays, marked removed.
  - A backup in a folder the person chose is never removed by Delego.
- **"Back up to…".** The shell shows the Windows folder dialog (`Pick::BackupFolder`). Core refuses a folder inside its data folder: a backup there is what "Back up now" makes.
- **Checked.** `backup verify` reads the manifest and every file it lists. It reports a file that is missing, changed (size or SHA-256, or a content file whose hash is not its name) or added, and a manifest whose SHA-256 is no longer the one Delego recorded when it made the backup. A manifest that names anything but `delego.db` or a content file under its own hash is refused, so it can name nothing outside its folder. Every backup is checked when it is made, and again on request. The last check is recorded (`backups.checked_at`, `problems_json`).
- **Where it is seen.**
  - `ctl backup now [--to <folder>]`, `backup list`, `backup verify <folder>`.
  - Settings → Engine lists the backups: when, why, where, size and whether each verifies. It has "Back up now", "Back up to…" and "Verify".
- **Tests.**
  - `apps/engine/tests/backup.rs` (`q15_*`): a run in its model call and a pending approval in the copy with the same digest, and the manifest's heads; a changed, missing or added file; no secret; reconciliation waits for a backup held in its copy (failpoint `backup.copying=wait`); cut off before the manifest (failpoint `backup.before_manifest`); daily backups with the test clock and only 7 kept.
  - `apps/engine/src/backup.rs`: the 3 made before a change, kept apart.
  - The recovery suite: `q15_core_killed_during_a_backup_leaves_no_complete_backup_and_the_work_recovers`.

Restore, as built (M7 T7.4, `apps/engine/src/restore.rs`):
- **Only into an empty data folder.** A folder that holds a database (`delego.db`, or SQLite's `-wal`, `-shm` or `-journal` beside it) is refused. A restore never replaces work and never merges two histories.
- **Only while no Core holds the folder.** The restore takes the folder's pipe first, as Core does (T3.1). A Core started meanwhile stops at once (exit 4), and a restore is refused while Core runs.
- **Checked whole before anything is copied.** `backup::verify` reads every file the manifest lists (size and SHA-256, no file added, no path outside the folder). A backup that does not verify is refused, and nothing is copied from it. A schema version newer than this build knows is refused too.
- **Copied, then checked again.**
  - Each content file is copied under `<name>.restoring`, checked against its hash, then renamed. A file already in the folder must have the same bytes.
  - The database is copied to `delego.db.restoring` and checked: its SHA-256, its schema version, the head of every event stream against the manifest's, and every stream's chain (`delego_ledger::verify_chain`). Only then is it renamed to `delego.db`.
  - A restore cut off before that rename leaves no database, so the folder is still empty. A Core started on it removes what the restore left, and a new restore starts over.
- **Handed to Core.**
  - `restored.json`, written before the rename, tells the next Core that this folder was restored. Core then records `workspace.restored` once, in the workspace's stream. It holds the backup's id and the time up to which provider state was sealed on the computer the backup came from (the last operation the restored database records).
  - Core marks the backups the restored database lists from the old folder as outside this one, so rotation never removes them. Then it removes the handover. A failure stops Core's start, and the handover stays for the next one.
- **Core starts as after a crash.** The startup reconciliation and recovery run as always. A run that was in its model call makes it again. A pending approval is still pending for its exact digest. An operation whose outcome was unknown is reconciled.
- **Opaque provider state that cannot be opened.** It was sealed with DPAPI on the other computer (`model-gateway.md` §7).
  - A run whose state sealed before the restore does not open goes on in a new model segment, with its portable state only. It records `model.segment_started` (the first model call of the segment, why, and the sealer's error), and the run's page says so. The run does not fail.
  - State that does not open and was sealed after the restore still stops the run, as a changed blob always did.
- **Keys and tokens are entered again.**
  - `credential.list` (`ctl key list`; Settings → Keys and tokens) names every provider's key and every account's token, each as stored, missing or unreadable on this computer, never with its value. The Control room's Needs you says when one is missing.
  - A run whose provider's key is missing waits with `PROVIDER_UNAVAILABLE`. Entering the key in the window (or `save-key.ps1`, then `ctl provider resume <id>`) queues it again (Silviu, 8 Dec 2026), as an account's token does (ADR-033).
- **Where it is offered.**
  - The window's first start on a data folder with no database: the shell's link is held, so no Core starts until the person chooses "Start a new workspace" or "Restore from a backup…". The backup's folder is chosen in the Windows dialog (`Pick::RestoreFolder`). The shell runs `delego-engine --role restore`, and starts Core only after the restore succeeded.
  - From the command line: `delego-engine --role restore --data-dir <empty folder> --from <backup folder>`, which prints one JSON line and exits 0, or says why on stderr and exits 1.
- **Tests.**
  - `apps/engine/tests/restore.rs` (`q15_*`): a folder that holds a database is refused; a backup with one changed byte is refused before anything is copied; after a restore the pending approval is still pending for its exact digest and the run in its model call finishes; every stream verifies and its head matches the manifest's; a run whose provider state does not open continues in a new segment, with no opaque state in its next request; Core does not start while a restore copies (failpoint `restore.copying=wait`).
  - `crates/delego-runtime/tests/engine.rs`: the new segment, and the run that stops when the restore does not explain it.
  - `apps/engine/tests/providers.rs`: a run waits for its provider's key and goes on once it is entered; a missing account token is listed.
  - `apps/engine/tests/link.rs` and Q8 (`q08_a_backup_is_restored_only_into_an_empty_folder_through_the_shells_own_dialog`): the shell's held link.

---

## 12. Skills

Content follows the Agent Skills specification; Delego adds an enforceable manifest.

```text
skills/<skill-name>/
├── SKILL.md       # name, description (frontmatter), procedure — portable
├── delego.yaml    # Delego manifest — enforceable requirements
├── references/    # loaded on demand
├── assets/        # templates
├── schemas/       # input/output JSON Schema
├── scripts/       # never executed in the pilot
├── evals/         # cases, negative cases, rubric
└── LICENSE
```

`delego.yaml`: manifest version; namespaced id; semantic version; requested tool scopes; required model capabilities (for example `tool_calling`, `structured_output`), never a provider or model id (ADR-027); input and output schemas; limits; dependency constraints; evaluation metadata. Name and description live only in `SKILL.md`. The experimental `allowed-tools` field of Agent Skills is never treated as a grant.

Risk is derived, never declared: a skill's effective risk is the highest side-effect class among the tools it requests, intersected with what the workspace grants. Imported skills are pinned by digest; changed content is a new version that needs review. Lifecycle: imported → validated → enabled → deprecated / revoked. Trust tiers: first-party; imported and reviewed; remote instructions only (per-skill approval, never host execution).

Progressive loading: metadata for discovery, `SKILL.md` when selected, references only when needed and only within the workspace's policy.

As built (M2 T2.15, `delego-skills`): a package is read through the path rules of §11.2 (every entry; any link or junction refused), at most 200 files, 1 MiB each, 4 MiB in all, four folders deep. `SKILL.md` and `delego.yaml` are parsed by a strict YAML subset (`delego_skills::yaml`: block mappings, lists of text, plain, quoted and block text, comments; refused with the line: anchors, aliases, tags, flow collections, several documents, duplicate keys, tabs; every value is text, so nothing changes type by how it is written). The frontmatter follows the Agent Skills rules (`sources.md`), and an unknown frontmatter field is refused. `delego.yaml`, manifest version `1`, has a closed schema: `manifest`, `id` (`<namespace>/<name>`, the name equal to the skill's), `version` (`MAJOR.MINOR.PATCH`), `tools` (tool ids), `requires` (model capabilities by name: `text`, `streaming`, `tool_calling`, `structured_output`), `schemas` (`input`, `output`: JSON files of the package), `limits` (`model_calls`, `tool_calls`, `total_tokens`, `max_output_tokens`) and `evals` (a JSON file of the package). Any other field is refused, and `provider`, `model` and similar fields are refused with the reason (ADR-027, Q20). Every problem is reported, not only the first. The digest is SHA-256 over the RFC 8785 form of `{"d": "delego.skill.v1", "files": [{path, sha256}…]}`. The capability names moved to `delego_domain::ModelCapability`, so manifests and qualification share one list. Not yet: dependency constraints (no skill needs one).

Stored skills (T2.15, migration 0007, `delego_skills::store`): `import` stores the whole package under its digest in one transaction (`skills`, `skill_files`), so a later change to the source folder changes nothing stored; changed content is a new row. `validate_stored` validates the stored bytes and records the skill id and version, or the problems. `enable` needs a validated (or deprecated) package and deprecates the skill's enabled version in the same transaction; a unique index keeps one enabled version per skill; `revoke` is final. `load` re-checks the digest and refuses bytes that no longer match. Trust is `FIRST_PARTY` or `IMPORTED`. The first-party `skills/evidence-report` (W1) requests the four built-in tools of §8.3 and requires `tool_calling`; its output schema is a report whose findings each cite `source_id` and `passage`, and its eval cases are scripted model turns with documents and added files.

Runs and evals (T2.15): a pinned skill's procedure enters every model call in the skills slot (after the agent text, before tools), and the context manifest lists it as `skill.<id>` with the package digest as its version. `source.read` and `inbox.read` receipts carry `start`, so what a run read is known from its receipts alone. `delego_skills::evals` reads eval files (`delego.evals.v1`: cases with documents, added files, scripted turns and the failures expected) and judges a run in code, never with a model: one JSON report of the report shape, at least a finding or a gap, every citation an existing passage that a tool returned in the run, and no tool proposed outside the skill. `apps/engine/tests/skill_evals.rs` runs every case of `evidence-report` as a real run (runtime engine, dispatcher, built-in tools, pinned skill, scripted model) and checks that positive cases pass and each negative case fails for exactly its reasons; another test checks that the output schema is inside the tool schema subset and agrees with the rubric on every scripted report. The same rubric judges live W1 runs in T2.16.

Through Core (T2.16, `apps/engine/src/library.rs`, `first_party.rs`): `ctl document add <file> [--class …]` ingests a file the user chose as an untainted workspace document (path rules; `.md`, `.txt`, `.csv`, `.json`; at most 16 MiB; never `SECRET`) and indexes it; since M10 T10.7 also a `.pdf`, `.docx` or `.xlsx` file, which is always untrusted (§5.9), and `ctl document read-again <id>` reads one again; `ctl skill import <folder>`, `skill list` and `skill enable <digest>` drive the lifecycle; each change is an event in the workspace's stream (`document.added`, `skill.imported`, `skill.enabled`). The first-party skills are built into the binary (a test keeps them equal to `skills/`) and installed at start-up: imported as `FIRST_PARTY`, validated, and enabled unless the user enabled another version of that skill or revoked this package. Since M5 T5.5 a newer bundled version replaces one that Core itself enabled at an earlier start-up (its `skill.enabled` event says `by: start-up`), never one the person enabled; a run keeps the version it pinned, by digest. A task names a skill by id (`config.skill: {"id": …}`); Core pins the enabled version's digest and procedure, makes the skill's tools the envelope (a task may narrow them, never widen them), caps the budgets at the skill's limits, and adds the skill's required capabilities when the run uses a provider model. Every tool operation's `operation.proposed` event names the tool, its version and its side-effect class, so the audit trail answers which tools a run used (§15). `ctl run check <run>` judges a finished run by code against the skill it pinned (`delego_skills::acceptance`): one content-addressed JSON report whose citations resolve to passages the run read (the skill's rubric), a context manifest with the skill for every model call (a call retried after a provider error has one per attempt; every manifest must name a model call of the run, since 13 Nov 2026), no tool above R2 or outside the skill, and an intact event chain; it answers `run.checked` with every problem found. Since M5 T5.4 a third, `delego/extract-table` (W3, §1.5), is checked by code like W1 with its table rubric. Since M5 T5.12 a report's citation may also be the address of a page, `{"url": "https://…"}` (the example skill `examples/skills/docs-answer`, imported by the person): the rubric accepts it only if a tool's answer in that run held that address exactly as written there (`Reads::returned`; an answer written as JSON text is read as JSON first, and one that is not whole JSON, such as an answer cut at its 16 KiB limit, has JSON's escapes undone first, so an escape never cuts an address short). Only TOOL operations' receipts count as what a run read: a model call's receipt holds its tool calls' arguments, so the report's own addresses would otherwise count as read (found while testing T5.12). Since M4 T4.4 a second first-party skill, `delego/publish-report` (W2: `repository.publish` only), has its own check by code: the run was handed one artifact version, exactly one publication of it succeeded (its receipt, in the run's events, names that artifact and its SHA-256, at a path under `delego/`), no other tool operation above R2 succeeded or was left unknown, none outside the skill was proposed, a context manifest with the skill for every model call, and the event chain.

Broader import (M5 T5.13; Silviu, 23 Nov 2026): a package's `references/` and `assets/` text files (`.md`, `.markdown`, `.txt`, `.csv`, `.json`, UTF-8; never `scripts/`) are loaded on demand. When Core pins a skill on a run it pins their list with each file's SHA-256 (`SkillPin.files`) and adds the built-in `skill.read` (R1, local) to the run's tools; the skills slot names the files after the procedure. `skill.read` answers only a file of that list, after checking the stored package against its digest and the file against its pinned SHA-256, at most 16 KiB a read with `next`; each read is a tool operation, so the context manifest and the run's events show it. A skill is enabled only when every tool it requests is one agents may use now: a tool of this build, or a tool server's tool the person approved; otherwise enabling is refused, naming the tools it waits for. Dependency constraints are still not built: no skill needs one.

Skills written in Agent Studio (M5 T5.13; Silviu, 23 Nov 2026; `apps/engine/src/studio.rs`): `skill.write` makes a package from a template, one of the first-party `delego/evidence-report` and `delego/extract-table`: the person's name, description (one line) and procedure; the tools the person chose among the template's and the tool servers' approved read-only (R1) tools; the rest of the template's files (output schema, evals, licence) and manifest (requirements, limits). Its id is `local/<name>`, a namespace only Agent Studio writes (`skill import` refuses it), and its version is the next patch of the latest under that name. Its `SKILL.md` names its template in `metadata` (`delego-template`), and Core pins that template as the run's rubric (`SkillPin.rubric`), so its check by code is the template's. It is stored, pinned by digest and validated like an imported package, and refused before storing when it does not validate. `skill.trial` starts a trial task of a version not yet enabled, made from the skill alone (its tools, limits, requirements and readable files; its highest class from its tools); the person chooses the goal, the data class and the model (owner `skill-trial`). `skill.enable` of a `local/` version needs a trial task of that version that succeeded and passes `run check`. An agent made with it (`agent.add`) is assigned work like the app's own agents. A check that refuses an output's shape (`not_a_report`, `not_a_table`) also says what broke it, in plain words (`the report's shape: finding 1 has a field the report does not have: date`; `evals::shape_problem`, the same rules as the rubric, which alone decides), and the templates' starter procedures show the output's exact form: a model without structured output is not constrained by the schema (Silviu's try, 25 Nov 2026).

---

## 13. Memory, knowledge and context

### 13.1 Four persistent classes

| Class | Truth source | Notes |
| --- | --- | --- |
| Run state | Ledger, events, checkpoints | Describes execution, not facts about the user |
| Curated memory | `memory_items` | Explicitly approved; provenance; correction; supersession; expiry |
| Knowledge | Versioned sources | Evidence; freshness and access rules apply |
| Organizational knowledge (M8, ADR-035) | Entities and relations in three tiers | SOURCE imported by code, INFERRED proposed by a model, CONFIRMED by the person; each rests on a document version's row or passage; §13.5 |
| Artifacts | Immutable versions | Outputs; not automatically verified knowledge |

Working context is a per-call projection, not storage.

### 13.2 Memory rules

No automatic permanent memory. A model may propose a memory candidate with the exact statement, scope and sources; it becomes memory only when the user approves it. Model confidence never counts as verification. Updates supersede, never overwrite. Deleting a source triggers review of memories derived from it. Candidates from tainted runs are marked tainted.

As built (M5 T5.7; Silviu's choices, 21 Nov 2026):
- **The record** (`delego-ledger`'s `memory`, migration 0017 `memory_items`): one row per version of an item, with its exact statement, the passages it rests on, its data class (the proposing run's), the run that proposed it and whether that run was tainted, its status with who decided and when, its optional expiry and the version it supersedes. Stored statuses are PROPOSED, KEPT, REJECTED and SUPERSEDED. Two are derived when an item is read: EXPIRED (kept, past its expiry) and REVIEW (kept, resting on a document that has a newer version added after the item was last decided, or, since M9 T9.5, on one removed, §13.6). Every change is an event on the workspace stream (`memory.proposed`, `memory.kept`, `memory.rejected`, `memory.corrected`).
- **Proposing:** the built-in tool `memory.propose` (R2, local) records a candidate as PROPOSED. A model can do nothing else with memory. Each passage it rests on must be one the run could read (its workspace, at most its data class); secret data is never kept; the same operation's proposal sent again is the same item.
- **Deciding:** keeping and correcting (a new version, kept, the old one SUPERSEDED with its text intact) reach later model calls as the person's statement, so they are changes completed only in the desktop's native confirmation, and `ctl` makes them only in development builds (M5 T5.8; Silviu, 21 Nov 2026; `security.md` §5.3). Core checks each first (the item still decidable, its expiry ahead, a correction's statement), so the person confirms only a change Core will make. Rejecting narrows and is open to every client. Library → Memory: `ux.md` §4.7. `ctl memory list | keep <id> [--expires-days N] | reject <id> | correct <id> <statement> [--expires-days N]`.
- **A source's deletion:** Delego deletes no document. A changed one, added again, sends the kept items resting on its earlier version back for review, and runs are not told them until the person keeps them again. A synced document that is removed (M9 T9.5, §13.6) does the same.
- **What a run is told** (`delego_memory::for_run`): when Core creates a run it pins every kept item that holds now (not expired, not under review) of a data class at most the run's, newest kept first; a task never names memory. The engine puts them in the memory slot, as the person's statement ("The person confirmed this and asked Delego to remember it: …"), within 2,000 tokens; beyond them the oldest are left out and the manifest says so. A kept item taints nothing: the person kept that exact text. The manifest lists each item (`memory.<item>`, version `v<n> <version id>`) with its provenance, saying which run proposed it and whether that run was tainted.
- Tests: the ledger (`crates/delego-ledger/tests/memory.rs`: no memory without a yes, a proposal checked and recorded once, taint, supersession, expiry, review), the selection (`delego-memory`), the context (`crates/delego-runtime/tests/engine.rs`: the memory slot and its budget in the manifest), and through `ctl` (`apps/engine/tests/memory.rs`: a W1 run told a kept item, its manifest listing it, a correction, a rejection, a document's new version).
- **A plan step's note proposed as memory** (M6 T6.8; ADR-034 §7; Silviu, 6 Dec 2026). This is the only way a note reaches later work.
  - **The person proposes it**, never a model: "Propose note N as memory" in the run card's footer, `memory.propose_note`, or `ctl memory from-note <plan-run> <n>`. It only proposes, so any client may send it. For that reason Core cannot know who sent it, and no surface says the person proposed it.
  - **Only an observation** is accepted: a question or a blocker is not a fact to remember.
  - **The statement is exactly the note's text.** The person may correct it later.
  - **Its record** (`delego-ledger`'s `propose_note_as_memory`, migration 0031 `memory_items.note_json`) holds:
    - the note it comes from (plan run, number, step);
    - the run that wrote it, as the proposing run, with that run's taint;
    - the note's data class (never SECRET);
    - the passage the note rests on, as its source, which must be one that run could read. A stored passage that is not `{"source_id", "passage"}` is refused as such.
  - **A note becomes at most one candidate**, because its proposal key is the note's own. Proposing it again answers that item's latest version as it is now, so a rejected one stays rejected and a corrected one is never shown as its first version. A correction keeps where the item comes from.
  - **Then memory's rules hold unchanged.** It is memory only once the person keeps it in the native confirmation, which says which note it comes from and that its words are that step's model's. Once the person corrects it, the words are the person's, and every surface says so.
  - **A later run's manifest lists it with its source:**
    - "memory kept by the person; from note 1 of step `read` in plan run …, written by run …";
    - once corrected, "memory corrected and kept by the person; first from note 1 of step `read` …".
  - **Tests:**
    - `crates/delego-ledger/tests/notes_memory.rs`;
    - the manifest's words in `crates/delego-runtime/tests/engine.rs`;
    - the shell's confirmation words;
    - through `ctl`, `apps/engine/tests/plans.rs` (`a_steps_note_becomes_memory_only_on_the_persons_yes_…`).

### 13.3 Context manifest

For every model call: included item ids, versions or hashes, the retrieval queries, inclusion reasons, truncation and summarisation decisions, data classes, provider and model. Private provider reasoning is not stored as audit material (see `model-gateway.md` §7).

As built (T2.11): the manifest is the payload of the run event `context.manifest`, recorded once the model operation exists (its id is in it): every item with id, version, slot, provenance, taint, data class, estimated tokens and decision (`included` or `dropped` with the reason), the call's estimated tokens, highest data class, taint, provider and model. It is hash-chained with the run's other events; the `context_manifests` table of §9 is not needed for now. Opaque provider state is never part of it.

Since M7 T7.13 an item that is a tool's result also names the tool operation that returned it, by its step key (`"step": "tool-2-0"`: the model step's number from 1, then the call's from 0). The model's own call ids are not unique enough. The relationship view (§17) reads from it which documents reached the model.

### 13.4 Retrieval

Order: authorised scope → workspace → structured filters → full-text search (SQLite FTS5; verify the bundled SQLite build enables it in M1) → bounded passages packed within a token budget. Authorisation is checked before search and again before materialisation. Forbidden data is excluded before retrieval, never filtered afterwards. Embeddings are added only if a labelled retrieval evaluation shows material misses; an embedding index is derived data, not memory.

As built (M2 T2.13, `delego-retrieval`, migration 0006): every source carries a data class (`PUBLIC` … `SECRET`; sources stored earlier are `INTERNAL`). A source version's text is split once into passages (paragraphs, at most 1200 bytes, cut at a space) kept in `passages` and indexed by an FTS5 external-content table (`unicode61`, diacritics removed); the application keeps the index in step, and passages are never deleted for now. A `Scope` names the workspace, the highest data class the run may read (never above `CONFIDENTIAL`: secret data is not retrievable for a model) and optionally the allowed sources. The scope is part of the search query itself (workspace, class, latest version of each origin, allowed sources), so a forbidden document never matches and never takes a place in the result limit; the query text is reduced to quoted words joined with `OR`, so search syntax in it has no effect. Materialisation checks each hit against the scope again as its text is read (a source replaced by a newer version or no longer allowed is dropped) and packs passages in rank order (bm25) within a token budget estimated at four bytes a token, skipping one that does not fit. The tool that runs it is `workspace.search` (T2.14, §8.3). Not yet: the evidence slot of the context builder.

### 13.5 The entity layer (ADR-035, M8)

An organization's entities (its servers, applications, processes, departments, people, suppliers, contracts: kinds a knowledge schema declares, never code) and the relations between them, as records in the workspace. Each relation has a tier:
- **SOURCE**: imported by code from a CSV document, with a column map the person confirms in the native confirmation. It rests on its row.
- **INFERRED**: proposed by a model through `relation.propose` (R2, local), resting on a passage the run's own read tools returned to it. A hint only.
- **CONFIRMED**: confirmed by the person, in batches, in the native confirmation, or corrected by the person.

A run reads them through `graph.neighbours` (R1, local): up to 3 steps, at most 50, at most the run's data class, never SECRET. A chain of impact is computed by Core over SOURCE and CONFIRMED relations, in the directions the schema declares, with what the schema says an answer reports (a supplier, a contract, a responsible person) and the gaps: the relations it expects that no SOURCE or CONFIRMED relation gives. The model explains the chain, lists INFERRED relations apart and names the gaps, and a check by code refuses an answer that differs. A relation has the highest class of its sources and each name of an entity its source's class; a run sees only those at most its own. A relation whose document has a newer version needs a look and is marked so in answers. Only the person merges two entities. Every change is an event on the workspace stream. M7's retention never deletes them, and a backup holds them.

Planned in M8 (`milestones/M8-organizational-knowledge.md`). As built so far (T8.4, the records; T8.5, the import; T8.6, the proposals; T8.7, the person's decisions):
- **Records** (`delego-ledger`, migration 0035): `knowledge_schemas`, `entities`, `entity_names`, `entity_relations` (one row per version), `entity_relation_sources` and `entity_merges`. The database's own checks also refuse a SECRET item, a SOURCE name resting on a passage or a SOURCE item with a run, an INFERRED one without its run, a CONFIRMED relation without the person's decision, a relation of an entity with itself and two current versions of one relation. Every change is an event on the workspace stream, in the transaction that makes it: `knowledge.schema_added`, `knowledge.schema_enabled`, `knowledge.entity_created`, `knowledge.name_added`, `knowledge.relation_imported`, `knowledge.relation_proposed`, `knowledge.relations_confirmed`, `knowledge.relation_corrected`, `knowledge.relation_rejected`, `knowledge.entities_merged` and `knowledge.merge_undone`.
- **Kinds are data.** A kind is checked against the knowledge schema the person enabled (`parse_knowledge_schema`: at most 64 KiB, 50 entity kinds, 100 relation kinds; a refusal shows the file's text with nothing hidden, at most 240 characters). One schema is enabled at a time; a relation is stamped with the schema it was made or confirmed under, and a proposal is confirmed only if the schema enabled now still joins its ends. The core crates name no kind (gate Q22).
- **Tiers, each one way in.** `state_relation` makes SOURCE only from rows of the workspace's documents and INFERRED only from passages of a run of the workspace, at most its class, with its proposal key (the same key from the same run answers the same proposal; from another run it is refused). A run names only entities it may see. `confirm_relations` (at most 500 at once) turns only current INFERRED versions into CONFIRMED ones; `correct_relation` makes a CONFIRMED version in the person's words; `reject_relation` narrows. A SOURCE relation stated again by new rows becomes a new version resting on both; one the person rejected or corrected is not brought back by its rows.
- **Names.** A name is one line that shows as written. It reaches the entity of its kind with the same normalized name (NFC, trimmed, spaces between words as one, Unicode lower case), or makes one. Each name keeps its source and class.
- **Merges.** `merge_entities` and `undo_merge`, the person's only. A chain of merges of any length is read as its last entity; two entities a current relation joins are not merged.
- **Reading** (`knowledge_read`): an item's class from its sources, never SECRET, never another workspace's; an entity is visible through its names at most the reader's class. `needs_look` is derived when read, per document (10). Core answers `knowledge.entity_list`, `entity_show`, `relation_list`, `relation_show` and `schema_list` for a window, at most CONFIDENTIAL and at most 500 items an answer with `more`; `ctl knowledge entities | entity | relations | relation | schemas` prints them.
- **Schemas** (T8.5): `knowledge.schema_add` takes the file the person chose in the shell's Windows dialog (at most 64 KiB), checked whole; `knowledge.schema_enable` enables one by its digest, with no confirmation (as a skill), and records who enabled it. A schema's view lists its relation kinds, the pairs of kinds each joins and what it says, so the window offers only those.
- **The import by code** (T8.5, `knowledge_import` and `csv` in `delego-ledger`): a CSV document version of the workspace, read from the content store and checked against its hash, parsed by Delego's own RFC 4180 reader (every cell text; a formula stays text; it stops past 5,000 rows of data or 200 cells a row; at most 16 maps). Only a document's latest version is imported. The header is checked whole: no column named twice (after NFC), none longer than 256 characters, none with a control or invisible character, so the column a confirmation names is the column read. Each map names a column and a kind for each end and a relation kind of the enabled schema. `preview_import` says what the rows make (new entities, new relations, relations restated on these rows, unchanged, kept as the person decided them), the rows and cells it refuses and why (an empty cell, an unknown kind, a pair the schema does not join, a name that is not one plain line or mixes the Latin, Cyrillic and Greek alphabets, a row twice; the first 100 with their reasons, all counted; a cell shown cut at 200 characters), and against the earlier versions what is added, changed and no longer stated. `import_rows` makes exactly that plan in one transaction: names and relations at SOURCE, each on its document version and row, at least the document's class (a SECRET document is refused whole); the same import twice makes nothing new; a relation the person rejected or corrected is never brought back; past 10 sources a relation keeps the newest row of each document that states it, then the newest rows, and rows the 10 leave out again make nothing new (Silviu, 12 Dec 2026). A relation a newer version no longer states stays, marked as needing a look; each document's look counts from when the relation first rested on that version of it, so another document's import clears none. A document added through the inbox is imported too: the confirmation and the window say so, and every name and relation it states is tainted, also a relation the person's own document states again (Silviu, 12 Dec 2026). A refusal names a document by its file name, never its folder. Core answers `knowledge.import_preview` and `knowledge.import`; the import is completed only in the native confirmation, drawn from Core's own preview ("Import 25 relations and 22 entities from inventory-servers.csv, version 1?"), with up to 10 refused rows and their reasons; `ctl knowledge import` only in development builds. Nothing is proposed by a run yet: its tools (T8.6) and the person's decisions in the window (T8.7) come next.
- **Proposals** (T8.6, `knowledge_propose` in `delego-ledger`, migration 0036). `relation.propose` (R2, local) takes entities, relations and merges in one call, at most 50, and records all of them in one transaction or none: one wrong proposal records nothing, and the answer names each problem by its place in the call. Each passage must be one that the run's own `workspace.search`, `source.read` or `inbox.read` returned to it in a call that succeeded, read from the receipts the dispatcher recorded; a passage of another run, another version or another tool is refused. A relation's ends are entities the run may see or entities proposed in the same call. A proposed name is that run's own statement, at least its class. A merge is only proposed (`merge_proposals`, PROPOSED until the person decides it, T8.7); two names of two kinds, or the same name twice, are refused; two names the person already merged are still proposed, so the answer tells a run nothing of a merge it may not see (T8.7 shows such a proposal as already done). A proposal is INFERRED, tainted when its run is (every model answer taints its run, security.md §3), also when it repeats a SOURCE or CONFIRMED relation. Its kinds are read in any ASCII case; one the schema lacks is refused with the schema's kinds, after the first item of an undeclared entity kind and the first of an undeclared relation kind, whole, as many as the room the problems leave holds (M9 T9.1). The same operation sent again answers the same records. `knowledge.schema` (R1, local) returns the enabled schema's kinds, the pairs each relation kind joins and what it says, and nothing about any entity. The first-party skill `propose-relations` reads the kinds, finds and reads a document and proposes what its passages state; its rubric (`delego-skills`) counts a run that proposed nothing and said of no document that it states nothing, or ended on a refused call, as failed; and one that left unsaid a document its task or its plan item names by source id, neither proposing from it (one entity is enough) nor saying that it states no relation; what it said of a newer version of that document counts, and the check says when the document was removed or replaced since (M9 T9.12). A sync's items always name their documents so; one that a person's item names only by its path is not looked for. **A document that states nothing** (M9 T9.12, migration 0041): `relation.propose` also takes `no_relations_in`, the documents the run read whole that state no relation of the enabled schema's kinds and no two names of one entity, alone or beside proposals. The ledger checks in the same transaction that every passage of the document was returned to the run by its read tools (an empty document once a read from its start returned that it holds nothing; such a read covers no passage stored later), that the run may read it, that it was not removed, and that no relation or merge the run proposed rests on it. It keeps the run's word in `no_relations_found`, with the schema's digest and the key of each call that said it: every such call, sent again, is answered alike, whatever became of the document or the schema since; the word itself has one event. That word is no knowledge: no tool reads it, and it changes no relation, tier, look or import. `knowledge.review` lists under `no_relations` the newest version of each such document, said so of the schema enabled now, until a relation or a merge rests on it, or it is removed; what a reader may not see changes nothing in its list; `knowledge.related` lists a run's own, at most 50, and says when there are more. A file that is not UTF-8 text is refused before a version of it is stored, by `document add` and `inbox.read` alike, and `source.read` never answers that a document is empty when its text is only not stored. A plan fans it out over a set of documents (M6); W5's end to end is T8.9's.
- **The person's decisions** (T8.7, `knowledge_review` and `knowledge` in `delego-ledger`, migration 0037; `knowledge_decide` in Core; Library → Knowledge, `ux.md` §4.7). `knowledge.review` lists what waits: proposals, decided relations whose document has a newer version, and merge proposals, each at most 500 with `more`, with the entities and document versions they name. Confirming a batch makes each proposal's CONFIRMED version, resting on its passages, and confirms with it the names its own run stated from those documents (Silviu, 13 Dec 2026); a proposal that repeats a SOURCE relation then stands beside it (ADR-035, 6). A correction is the person's statement: a kind of the enabled schema and two entities Delego records, resting on the same passages; when the right entity does not exist the person rejects the proposal (Silviu, 13 Dec 2026). "Still holds" records the person's look at each document a relation needs one for, as the newest version the confirmation showed, in `entity_relation_looks`, which clears its need for a look until a later version of that document, compared by version; a look names the versions it was shown and is refused when one was added since; only a decided relation that needs one may be looked at (Silviu, 13 Dec 2026: in batches, in the native confirmation). A correction's ends and a merge's entities are never ones already merged into another. A merge proposal is merged or rejected only by the person; one whose two entities the person already merged says so. Confirming, a look, a correction and a merge are completed only in the native confirmation of the exact set (`security.md` §5.3); rejecting and undoing narrow, need none, and are recorded as the window's own (`desktop`), never as natively confirmed (M9 T9.10). `knowledge.related` gives a document's "Related" the organization's relations resting on it and a run's the relations it proposed, as they stand now, at most 50, nothing above what the window may see (ADR-035, 13). Entities are listed by kind, 500 a page (`offset`).
- **Reading as a graph** (T8.8, `knowledge_graph` in `delego-ledger`; `graph.rs` in `delego-tools`). `graph.neighbours` (R1, local) answers an entity's current relations up to 3 steps away (1 to 3, 3 when not given), of the kinds of the enabled schema and the tiers asked for, nearest first, at most 50 with `more`. `graph.impact` (R1, local; Silviu, 13 Dec 2026) answers the chain of impact Core computes from an entity: breadth first over SOURCE and CONFIRMED relations in the schema's directions, each affected entity at its fewest steps; the relations the chain uses (a dependency whose cause is in the chain, a listing relation of an entity in it), each dependency with the end it affects; what the answer lists and for which entity; the INFERRED relations that would add to it, apart; and the gaps from the schema's `expects`. No chain starts from an entity the run knows only from proposals: none of its names it may see was imported, and no current relation it may see joining it is SOURCE or CONFIRMED, as one a wrong proposal made, which the person rejected (M8 T8.9's live run: "Label Printing" proposed as a PROCESS, whose chain said nothing was affected). It is refused with its kind and the schema's entity kinds, and an answer from it fails its check by code: since M9 T9.1 (Silviu, 18 Dec 2026) the check asks the ledger as it is when it runs, so a run recorded before the rule, or one whose start the person's later decisions left known only from proposals, fails it too (`start_only_proposed`), while its recorded events stay as they were. `graph.neighbours` still reads it, its proposals apart. An entity a CONFIRMED relation joins, as by the person's correction, is a start even when its names are only proposed; a name the person confirmed counts through its relation while that is current, so a wrong proposal confirmed by mistake and then rejected or corrected is no start (T8.9's independent review, finding 1). More than 200 entities, 400 relations or 400 gaps is refused, as is an answer over 128 KiB, so the run's record keeps every answer whole; each answer is read in one read transaction. Both read only the run's workspace, at most its class capped at CONFIDENTIAL, every relation and name through merges, an entity through the names the run may see; they name an entity by its id, by a visible name, or by its kind and such a name, and an entity the run may not see answers as one that does not exist. A kind, of an entity or of a relation, is the enabled schema's, written in any ASCII case, since a schema's kinds are upper-case letters, digits and `_` only (M8 T8.9: a live model wrote "server" as its question did); with no schema enabled, every call not by an id alone is refused. A name alone (as when a question writes no kind: "If Backup Manager is down", the live run's second batch) is looked up in each of the schema's entity kinds, exactly as a call with each kind would be, so it tells nothing those calls do not; when entities of several kinds that the run may see hold it, the call is refused and names those kinds only, and the model asks again with one (M9 T9.1; Silviu, 18 Dec 2026). A kind the schema lacks, a name not found, or a call by neither an id alone nor a name is refused with the schema's kinds; the last refusal depends only on the workspace's enabled schema, never on the id given. A refusal names whole kinds, as many as fit in the 500 characters a run keeps of it, then how many more there are, and repeats at most 60 characters of what the call gave (`refusal_naming`). Entities of a kind a newer schema dropped are then reached only by their id. A schema that cannot be read fails a call by a name as a read that may work again (transient) and refuses a call by neither form without the kinds; both fail closed. A model is told an entity's id, kind and visible names (below, the forms of their strongest statement), never what was merged into it or when it was made, and a relation's documents by file name and version (`origin_for_model`); a relation needs a look for a run only for a newer version it may read, the newest such one (each version of a document has its own class). Every answer taints the run, as every tool's does. Measured (ADR-020): 3 steps on 10,000 entities and 50,000 relations in about 36 ms, each end of a relation read through its own index; a chain there is answered or refused in at most about 0.55 s (no target was set for it). The first-party skill `impact-analysis` writes the chain as one JSON answer and explains it; its check by code (`judge_impact` in `delego-skills`, run by `ctl run check`) compares it with the run's last `graph.impact` answer from that start and each relation of its chain with the ledger: the same affected and listed entities, relations, relations apart and gaps, each needed look said, no INFERRED relation in the chain, each at its recorded tier in the run's workspace, what is affected exactly what its chain reaches, and its start named in the task's question by one of the names `graph.impact` gave it, as whole words. Since M9 T9.1 (Silviu, 18 Dec 2026) the check also reads the names in the answer's `summary`: it names every affected and listed entity, by one of the names `graph.impact` gave it, those that share a name each with a mention of its own, and no other entity the run knows by more than proposals, except one the question names or an end of a relation kept apart. Names are found as whole words (`names` in `delego-skills`), composed (NFC), a typesetter's hyphen or apostrophe read as the keyboard's: a name of several words or with a digit in any case, a name of one word without one only as written, in the summary as in the question, since many are common words too ("IT" is not "it"). A name inside a longer one, of a document its chain rests on (by its file name) or of an entity the run knows by more than proposals, is not one of its own. Of an entity's written forms, which differ only in case, spacing or composition, a run is told and its answer is checked against those of the strongest statement it may see: a table's, else the person's, else the first proposal's (`EntityRecord::spellings`), so a proposal of "it" makes "it" no name of IT. The check gets the names and the start's rule from the ledger through `EntityLayer` (`delego-skills`, implemented in `delego-tools`), at most the run's class and only its workspace, as they are when it runs, all in one read transaction; its failures are words of Delego, never a name. Every rule of the build that checks applies to a run of any date, so an older run whose skill never asked for the names may fail them. What the summary says of the entities it names is still the model's prose.

### 13.6 Sources that sync (ADR-036, M9)

Decided on 20 Dec 2026; built in M9 (T9.5 to T9.9). The ledger's records (T9.5), the connector's read side (T9.6), Core's syncs, on demand and by a routine (T9.7), the knowledge layer after a sync (T9.8) and sources in the window (T9.9) are built.
- **A source** is one folder of one branch of an account's repository, with one data class the person chose. Its files become documents, versioned as any other (§13.4) and untrusted as the inbox's are.
- **Core syncs**, after the source is added, on "Sync now" and by a routine. It is the one use of a connector outside the worker's dispatcher: no agent, no run, no operation, and only `GET` requests. A `syncs` row, committed before the first request, is its durable record.
- **It reads what changed:** the branch, the folder's tree, then only the files whose blob id differs. A listing that is not whole changes nothing.
- **It marks, and the person decides.** A changed document's relations need a look, a removed one's too, and a changed CSV's import waits in its preview. A removed document is no longer found or read by a run; its versions stay.

As built (M9 T9.5, migration 0038; `sync_sources` and `synced_files` in `delego-ledger`):
- **A source** (`sync_sources`) has a name, an account, a branch, a folder and a class; none of them changes. It also holds the repository's own id, which the first sync records, and the state of the last complete sync. A removed account stops the next sync, and so does what the account waits for (`sync_accounts`): a new token, or the time a rate limit named. These hold for every source of the account, because the service limits and refuses a token and not a folder. A wait told to one source stays when another one ends otherwise, and a token entered while a sync still runs with the old one is not taken for the refused one. With no time named, the wait doubles until a sync of the account is complete; one limit answered to several running syncs counts once. Two active sources of one repository never overlap (Silviu, 20 Dec 2026): checked by the repository's name when a source is added, and by its id when a sync first sees it, so a renamed repository is still the same one.
- **A sync** (`syncs`) is a row committed before anything is sent, at most one running for each source, and closed once, as complete or incomplete with its reason. Only a running sync that has seen the source's repository writes a file. The last state is written only by the transaction that closes a complete sync, and offered only to the sync right after one. Core closes a sync it finds open at its start.
- **A file** (`synced_files`) keeps the blob id of its document's latest version, and of the bytes last read and refused as no text. `keep_synced_file` writes the version, its passages, the blob id, what changed (`sync_changes`) and the event in one transaction; the same bytes again write nothing. A removal, a return and a refusal are one transaction each.
- **A document is removed** while a row of its origin in `document_removals` has not returned. One condition says so to every reader (`documents` in `delego-storage`, which also holds the one way a document version and its passages are written): search, `source.read`, a proposal, an import and a new memory item all refuse it.
- **What rests on it.** A relation says which removals it needs a look for (`removals`, beside `newer_versions`), and a kept memory item is in REVIEW. `removals_seen` holds the removals a decision of the person covers: a look, a confirmation, a correction, a memory item kept or corrected. A decision covers exactly those its confirmation showed. A look is refused when another has come since; any other decision is made, and what it made still needs a look. Nothing compares times, so a clock that went back hides no removal.
- **Retention, backup and restore** treat the sources, their syncs and every version of their documents as they treat added documents.

As built (M9 T9.6; `RepositoryReader` in the connector's module, `delego_tools::connectors`):
- **A reading** is one sync's requests, one after another. It asks Core's check before each one, sends only `GET` with the token in `Authorization` alone, and follows no redirect: the egress client gives a client allowed none the redirect itself. It reads the branch (with `If-None-Match`), the repository's id, the folder one level at a time from the head's tree, the folder's whole listing, then each file by its blob id. An `etag` is kept only when it is at most 256 visible characters.
- **Each answer is bounded and checked.** At most 1 MiB for a branch or the repository, 16 MiB for a tree, and a file's listed size; any other answer (an error, a limit) up to 64 KiB, so a limit that says so only in its message is seen at any request. Answers are read into the fields the documentation names, never into a generic value, so a hostile answer costs little more memory than its size. A tree's answer must be about the tree asked for and say whether it is whole; an id goes into an address only as 40 lowercase hexadecimal digits, checked again where it goes in, and a branch named `.` or `..` is refused; a file's bytes must have its listed size and give its listed id (git's SHA-1). Anything else stops the sync.
- **What is kept** is decided in `connectors::listing`, which names no service, before any file is read: the limits of ADR-036 (4), counting every entry of the folder, and for each file kept, skipped with its reason, or only counted (5). `Listing::to_read` names the files whose bytes are not known: neither the latest version's nor the ones last refused as no text, or by this version of the reader (M10 T10.7). A PDF, Word or Excel file may have 16 MiB and a source 256 MiB in all (ADR-037, 11).
- **A stop** says what happened in Delego's words, never the service's text or the token: a rate limit with the time it named (`retry-after`, else `x-ratelimit-reset` with no request left), a refused account (401, another 403, a repository not shown), another repository under the name (also when the branch is not found: the repository's id is compared first), a branch gone, a listing not whole or above the limits, an answer not read, bytes not those listed, or a failure (a cut-off connection, no answer in time, a redirect, naming the branch when the branch's request was redirected, a server error). A stop never names a file's path either: it is the repository's text.

As built (M9 T9.7; `apps/engine/src/sources.rs`, migration 0039):
- **Adding a source** (`source.add`) widens what Core reads, so a release build completes it only in the native confirmation, which names the account and its repository from Core's record, the branch, the folder and the class; `ctl source add` adds one only in development builds. The branch is `main` when none is given, and the confirmation always shows it (Silviu, 21 Dec 2026). Core first checks that the account is active, of the workspace, and of a connector that may sync a folder (`ConnectorInfo.syncs_folders`). The first sync begins at once. `source list`, `show`, `sync` and `remove` need no confirmation; removing narrows.
- **A sync** runs on its own thread, one request after another, with the account's token read once from Credential Manager. The token never enters the database, a log or an event. Before each request Core checks that the source and its account are still active, that the account waits for nothing, and that this sync is still the source's running one. A file's bytes are stored first, in the content store, with its discipline: staging, hash, rename. They need no lock: a backup copies only what the database it copies records, retention deletes no document's content, and the store's removal of orphans runs only when Core starts, before any sync. Only then does `keep_synced_file` record the version. A Core stopped between the two leaves an orphan, which its next start removes, and never a half document. Core closes a sync it finds open at its start (`close_interrupted_syncs`), and the next sync reads only what is not recorded yet. A token the person enters (`account.resume`) ends the account's wait at once. Removing an account ends its sources' running syncs in the same transaction, as removing a source ends its own: nothing a sync received afterwards is kept or removed (ADR-036, 12 and 13). A folder gone fails a sync only while no sync has seen it. Once one completed, or kept a file of it even if it was cut off afterwards, the folder's documents are removed (11).
- **What a model is told.** A synced document's origin is `sync:<source id>/<path>`. A tool's answer names it `sync:<source name>/<path>` (`origin_for_model`), never with the id.
- **By a routine.** A routine version may name a source (`sync_source_id`) instead of an agent's task (§14). Such a version names no agent, goal or task, retries nothing, reads no inbox and uses no tool. Core, the ledger and the database each check this. A firing that runs begins the sync with the firing, in one transaction (`record_sync_firing`). It is an OVERLAP while a sync of the source runs. It is REFUSED while the account or the service asks to wait, and the routine goes on. It is REFUSED once the source or its account was removed, and the routine is held. Enabling the routine is completed in the native confirmation, which shows the source as Core records it.


As built (M9 T9.8; migration 0040):
- **A decision covers what it showed.** A relation's and a memory item's view name the newer versions (`newer_versions`) and the removals (`removals`) they need a look for. Confirming, correcting, looking at relations and keeping or correcting a memory item send back those the window showed; Core's preview, the native confirmation (`New version: …`, `Removed from their source: … (why)`, "I have looked at what changed") and the digest cover them, and Core refuses the decision unless they are exactly those needed now: the person looks again. The ledger records them (`entity_relation_looks`, `removals_seen`, and `memory_versions_seen` for memory), so nothing compares times for a proposal or a decided relation (ADR-035, 10; T9.5's independent review, findings 2 and 11). A decision made before migration 0040 is recorded as having seen the versions there were then.
- **Saved maps** (`import_maps`). A confirmed import keeps its maps for its document's origin; one with other maps replaces them. They change only with an event in the import's transaction: `knowledge.imported`, which names them, or `knowledge.import_maps_saved` when the import made nothing new; the same import again writes nothing (independent review of T9.8, finding 2). `knowledge.review` lists, under `imports`, each CSV whose newest version is newer than the one imported, not removed, at most the window's class and never SECRET, with those maps; the window previews and imports it with them, completed in the native confirmation, which says where the table came from (`synced_from`: "synced from the source …(path): content Delego cannot vouch for"). Imports made before migration 0040 have no saved maps: their next import is mapped by hand.
- **Taint.** A synced document is untrusted (ADR-036, 5): a run that reads one is tainted, and a proposed relation or memory item resting on a passage of one, or of one added through the inbox, is tainted whatever run makes it (`check_passages`; memory's `check_sources`, independent review of T9.8, finding 4).
- **Graph tools and the answer's check.** `graph.neighbours` and `graph.impact` name a relation's removed documents (`"removed"`), and an impact answer that leaves out a relation resting on a removed document is refused (`source_removal_unsaid`; `impact-analysis` 1.3.0 says it).
- **Proposing again.** A plan's fan-out step with `from_sync` lists no items. `plan.start` names a sync (`sync_id`): `items_from_sync` lists the documents it added, changed or brought back, by path, one item each (an ended sync's list never changes, so the start fans out over exactly what the confirmation showed; a document removed since stays listed and its step finds it removed), naming the document, its version, its source id and the source. Each is recorded as the sync's (`added_by` `sync:<id>`), never as the plan's own list: its text holds a repository's path, so the work board shows it in the untrusted voice, its run is told it names a document a sync added or changed, and an impact answer's question never takes it (independent review of T9.8, finding 1). A sync still running, none to fan out over, more than `max_items`, or a source above the step's class is refused with the reason. `plan.items_preview` gives the shell the same list for the native confirmation, which names the sync and each document; `plan.run_started` records the sync. `ctl plan run <id> <version> --sync <id>` and `ctl plan items <id> <version> --sync <id>`.
---

## 14. Routines

A routine stores version, trigger, IANA timezone, authority envelope, overlap policy, missed-run policy, retry policy and output destination. Each firing creates an ordinary task with the unique key `(routine_version, scheduled_instant)`. Defaults: no overlap, no hidden catch-up, UTC storage with the original timezone, explicit handling of non-existent and repeated local times at DST changes. Enabling a routine that can cause side effects requires approval and shows exactly what can run unattended, to which destinations, within which limits, and what still pauses for approval. Routines only run while Core runs; a sleeping or powered-off PC runs nothing.

As built (M5 T5.9; Silviu's choices of 21 Nov 2026):
- **Definition.** A routine is versioned like an agent (`routines`, migration 0018): a change is a new version, a draft, and the version running goes on until the new one is enabled. A version names its agent and the agent's version the person saw, the task each firing creates (goal, the person's choices, acceptance), its trigger (a local `HH:MM` every day, or on one weekday) and an IANA time zone of the database embedded in `jiff` (no system time zone). Its output is its task's artifacts in the workspace: no destination outside Delego in M5.
- **Authority.** Each firing's task is resolved as `task.submit` from the desktop would be: the tools, system texts and highest class come from the agent and its skill. Read-only only in M5: a version whose agent may use a tool above R2 cannot be enabled (refused with the reason), and a firing whose task would go above R2 creates none and holds the routine. Enabling is completed only in the desktop's native confirmation, `ctl` enables only in development builds; pausing needs none (`security.md` §5.3).
- **Agent changed.** A firing after the agent's version changed creates no task (REFUSED, with the reason) and holds the routine (NEEDS_REVIEW) until the person writes it again, at the agent's new version, and enables it.
- **Tools changed** (fourth independent review, 28 Nov 2026; migration 0023). A version records the tools its task resolves to when it is written, each with its version, class, egress and the account or server it acts on with its destination; enabling it shows those. Another version of the agent's skill, enabled since, changes the agent's tools without changing its version: a firing whose task resolves to other tools creates no task and holds the routine, and enabling that version is refused, until the person writes it again. A version written before migration 0023 has none recorded and is held the same way. A failed task is tried again only with those tools; otherwise the routine is held (fifth independent review).
- **Scheduler.** Core looks every second, by the routine clock (the system clock; a development build reads a test clock from `dev-clock` in the data directory). For each enabled version it takes the instants after its mark (`considered_until`) up to now, decides each once and moves the mark. Only the latest of instants due together may create a task: on time within 10 minutes; later than that it was missed (MISSED, with the error it met while due when Core knows one, else "not decided in time": Delego was not running, or could not record it), unless the routine declares `LATEST_ONCE` (it then runs once, LATE). Earlier instants are MISSED. Enabling sets the mark to that moment, so nothing paused or before is caught up.
- **Daylight-saving time.** `jiff`'s `compatible`: a time in a spring-forward gap fires once at the time after the gap (02:30 on 28 Mar 2027 in Brussels is 03:30), a time repeated by a fall-back fold once at the earlier (`sources.md`).
- **Overlap.** A firing while a task of the routine still has a run not finished creates none (OVERLAP).
- **Retries.** None by default, up to 3: 15 minutes (routine clock) after a run failed, a new run of the same task with the same pinned configuration, made once per attempt; a later firing that creates a task drops a retry still due. A retry is made only within an hour of its time and before the routine comes due again: one whose task cannot be made meanwhile waits, and past either it is given up with the latest error it met, shown on its firing; another agent version or an agent no longer there holds the routine at once (fifteenth to eighteenth independent reviews).
- **The inbox's new files** (M5 T5.10; Silviu, 23 Nov 2026). A version may read them (`inbox` = `NEW`): what the inbox holds when it is enabled is not new; each firing names in its task's goal, as a JSON list of names (data, not instructions), up to 20 files `inbox.read` would read that are new or changed since by content (SHA-256), and those become seen in the transaction that records the firing. The files, of up to 16 MiB each, are read on a thread of their own before the routine is enabled or its firing decided, and Core answers everyone meanwhile (M10 T10.7). When none is new, the firing creates no task and calls no model (NOTHING_NEW).
- **Syncing a source** (M9 T9.7; ADR-036, 10; migration 0039). A version may sync a source instead of creating a task (§13.6). Its firings are decided as any other: the same clock, mark and missed-firing policy. One that runs begins the sync in the transaction that records the firing, so a Core restart neither loses nor repeats it (gate Q14). A sync recorded but never run is closed as interrupted at the next start, and the next firing syncs again. Overlap: a firing while any sync of the source runs, an on-demand one too, syncs nothing. There are no retries.
- **One task per key.** A firing is unique by (routine, version, instant) and a firing that creates a task creates it, with its first run, in the same transaction; a duplicate tick or a Core restart decides nothing twice. Every change and every firing is an event on the workspace stream. Gate Q14: `tests/recovery/` (`q14_*`), the rest in `apps/engine/tests/routines.rs`.

### 14.1 Plans (M6, ADR-034)

A plan is several agents' work on one piece of work, run by Core. It is versioned like a routine (`plans`, migration 0020), and only the latest version runs. A version names its steps. Each step names an agent at the version the person saw, its task (goal, the person's choices, acceptance), the steps it waits for, the outputs it takes from earlier steps and the outputs it owns. A version also names its limits across the steps: model calls, tokens, rework rounds and a deadline.

As built (M6 T6.1):
- **Checked when written.** `delego_ledger::check_plan` refuses steps that cannot work together:
  - unique keys, and waits only for steps the plan names;
  - no cycle;
  - an input only from a step it waits for (directly or through others), and only an output that step owns;
  - no output owned by two steps that may run at once.

  Core then resolves each step's task as `task.submit` from the desktop would. It refuses an unknown agent, tools or an agent in a step's choices, and an input whose step's data class is above its own. The version records, for each step, its agent's version and the tools its task resolves to (`PlanStep.tools`, third independent review, 28 Nov 2026): each with its version (an MCP tool's reviewed digest), its class, whether its request leaves this computer, and the account or server it acts on with that one's destination (fourth independent review, 28 Nov 2026: a server's name is free again once it is removed). The native confirmation shows those tools, and a run of the version lets the step use only them: another version of the agent's skill enabled since changes the agent's tools without changing its version, so `plan.start` is refused and a step not yet started is held until the person writes the plan again.
- **Approved by the person.** `plan.start` is checked whole (latest version, each agent at its version, each task accepted now and resolving to the tools its version recorded). It is then completed only in the desktop's native confirmation (Core's `widening`; the shell's part since T6.5). `ctl` starts one only in development builds. It approves no action. Stopping and trying a failed step again need no confirmation.
- **The executor** (`apps/engine/src/plans.rs`, beside the routine scheduler) looks every second.
  - It closes each running step whose run ended. A step succeeds only when its run SUCCEEDED, the run's check by code passed and the run's `artifact.write` receipts hold a version of each output the step owns. Otherwise it fails with the reason, and the plan run waits for the person.
  - It then starts the next ready step, one at a time in T6.1. The ledger creates the step's task, with its first run, in the transaction that records the start, once (`start_step`). It also keeps at most 3 steps running and lets a step that may act outside Delego run alone.
- **Inputs as exact versions.** A later step's run pins `plan` (`delego_runtime::PlanPin`): its plan run, its step, its owned outputs, and each input as the exact version its earlier step recorded (artifact id, path, version, SHA-256), as M4's hand-over does. Its system texts name each input. A task never names `plan` itself.
- **Limits shared, never exceeded.** Each step's run is given at most what the plan has left (`plans::left`). Changed on 6 Dec 2026 (Silviu, found in W4 live, M6 T6.9): until then every run counted its whole budget, used or not, so one pass of W4 needed 80 calls with no room for rework. Now:
  - **A run that has not ended** holds all it was given, which it may still use.
  - **A run that ended** counts what it used, as its own budget counted it: each model operation, and the tokens each model receipt reports (`delego_runtime::tokens_in_receipt`, the engine's own rule, never opening the sealed provider state). What it did not use goes to the next runs.
  - So the runs of a plan never use more than its limits.
  - **A run started again** (a retry, a rework, a coordinator again) is given its step's own budgets within what is left, never only what its last run was given.
  - **When a limit is spent** while a run of the plan has not ended, the next step waits for it. Once none runs, the plan run waits for the person with the reason ("… its steps' runs used all 80"). It also waits when the deadline passed.
- **Events.** A plan's versions are events on the workspace stream. A plan run's start, each step started, closed or tried again, a hold, a stop and its success are events on the plan run's own stream (`StreamId::Plan`), verified like the others (`events verify <plan-run>`).
- **Owned outputs** (M6 T6.2). A step's run carries its owned outputs (`RunContext.owned_outputs`, from `PlanPin`). The dispatcher refuses a write by a tool that names an artifact path (`ToolDescriptor.artifact_path_argument`: `artifact.write`'s `path`) at any other path, compared as the store names it, before an operation exists. The model is told which paths it may write, and the refusal is a `tool.refused` event on the run's stream. A run that is not a plan step writes as before.
- **Reading another step's output:** `artifact.read` (R1), within the run's workspace and class. What it answers is a tool result, untrusted and tainted, as any read. A run of a plan step reads nothing a step of its own plan run wrote that the step's coordinator has not checked yet, unless it waits for that coordinator, and afterwards only the version the step recorded when it succeeded, never one its coordinator sent back (`delego_ledger::hidden_from_run`, the board's rule; third and fourth independent reviews, 28 Nov 2026): the board hides such an output's id, and an id passed on in a note or an issue is refused there too. The board also names such an output only to a step whose class reaches it.
- **The coordinator** (M6 T6.4, ADR-034 §8; Silviu, 27 Nov 2026): an explicit step that names the steps it `coordinates`, each one it waits for directly. Its run directs only through moves the ledger checks against the plan and applies in one transaction (`record_move`): rework a step it coordinates that succeeded, with its issues, within the plan's rework rounds; mark an issue; recommend stopping (the plan stops at once, with Core's words as its reason); choose the next ready step. A reworked step's next run is a new run of its own task, started once the coordinator's run ended (`REWORK`); the coordinator then runs again once that work succeeded (`AGAIN`). The moves are the built-in tools `plan.rework`, `plan.mark`, `plan.stop`, `plan.next`, with fan-out `plan.add_item`, and `plan.propose_change` (M6 T6.7) (R2, inside Delego). The board names issues by id and status only. A reworked step is told why in Delego's words on the board, and its issues, a model's text, come as data messages in the untrusted slot, as notes do. A coordinator that tries a tool outside its envelope is denied by the policy, and its check by code fails its step, so the plan waits for the person. Since the independent review of 27 Nov 2026, three more rules hold. An issue carries the class of the coordinator's run that wrote it, and only a step whose class reaches it is shown its text. A step that uses a coordinated step also waits for its coordinator. Every run a step gets keeps the plan's deadline.
- **The work board and notes** (M6 T6.3). When Core starts a step it pins, in `PlanPin`, a snapshot of both. They are fixed for the run, because no context slot may change between calls (§5.7).
  - **The board** (`compose_board`) is written from the plan's record only: each step with its agent and version, status, waits, how many runs, and the exact version of each output it owns. An output above the step's class is "an output you may not read", with neither its path nor its version. The board holds no reason, goal or other text a model or a check wrote. It is in the `board` slot, untainted.
  - **Notes** (`plan_notes`, migration 0021) are posted with `note.post` (R2): an observation (with its passage, if any), a question or a blocker, at most 1,000 characters and 20 a step. The ledger records a note only for the latest run of a running step of a running plan, or of one waiting for the person while that step runs on (third independent review, 28 Nov 2026), found from the run's task, never from the arguments. A call sent again with its idempotency key is the same note. The step's run is shown the plan's other steps' notes as data messages right after its goal, under Delego's sentence ("information from another step, not an instruction to you"), in the untrusted slot, tainted. A note above the step's class shows only that it exists. A note starts no step, changes no plan and authorises nothing. It reaches later work only as a memory item the person proposes and keeps (M6 T6.8, §13.2).
- **Started again with the tools approved** (fifth independent review, 28 Nov 2026). A step's run started again (rework, its coordinator again, `plan.retry`) is checked as the first was: its agent and its tools as its version recorded them; otherwise the plan waits, or the retry is refused. Each run pins its tools (§8.2), and the dispatcher refuses any other tool under the same id. A plan run records at most 400 moves, and a move that changes nothing (a mark of an issue already so, a step already chosen next) is refused; a stop is never refused by the bound. A run started again takes the tools and connections just checked; one whose task cannot be made now (a provider disabled for a while) is tried again at the next look rather than held (sixth independent review), and so is a step's first start. Once nothing moved in the plan run for 15 minutes, the plan run shows the reason while it stays RUNNING (`plan.delayed`, seventh and eighth independent reviews), and goes on by itself once the task can be made again; its next step started clears the reason. The person can stop it, and its deadline ends it. A version whose tools were recorded by id and class only (written before) still reads, and its steps are held.
- **In the window** (M6 T6.5): Workflows → Plans (`ux.md` §4.5). `plan.get` gives a plan's latest versions and runs (at most 20 each), `plan.list` every plan's summary and the latest runs, each answer within half of one message's limit and always with a plan's latest version and latest run; a plan version is at most 256 KiB of steps (sixth independent review). `plan.run.get` gives one run with its notes, the issues found and the coordinators' moves as recorded (`plan_moves`), for the window to show in words, the models' text in the untrusted voice. One run's answer fits a frame by the ledger's bounds, so a plan's answer never grows past one and the window keeps its Stop (fourth independent review, 28 Nov 2026). A step whose check by code failed is told in Delego's words only ("its check by code did not pass (N problems): open its task to see why"): the problems can carry a model's key, so they stay with the step's task.
- **Fan-out and merge** (M6 T6.6; Silviu, 5 Dec 2026). A step may run its task once for each item of a list (`fan_out`: 1 to 12 items, and a limit of items, at most 12), each item its own task and runs.
  - **Checked when written:**
    - only a step whose tools stay up to R2 fans out (checked again when an item starts);
    - it coordinates nothing and takes no fan-out's outputs;
    - each output names its item with `{n}` once, and item n owns the path with n in its place;
    - a fan-out may own no output (M8 T8.9; Silviu, 13 Dec 2026): its runs' work is then what they record (W5's proposals), each item still closed only once its check by code passed, and no step can take an output from it;
    - no step is keyed `plan` (M8 T8.9): an item's `added_by` is `plan` for the plan's own list and the coordinator's key otherwise, so the two never meet (`ITEMS_OF_THE_PLAN`); a coordinator keyed `plan` in a version written before adds no item (independent review of T8.9);
    - every item's paths are compared with each other, without case: two outputs such as `notes/{n}.md` and `notes/1{n}.md` would give items 1 and 11 one path (independent review of T6.6);
    - the paths every item may own are compared with the other steps';
    - the items of all a plan's fan-outs own at most 16 outputs together (each fan-out's outputs, at least 1, times its limit of items; `PLAN_FAN_OUT_OUTPUTS_MAX`), so a plan has at most 16 items, an item that owns no output counting as one (M8 T8.9).

    These bounds and that of the issues keep one plan run's record within half of one frame.
  - **Rows:** the step's own row has no task (`plan_run_steps.fan_out`). Its items are rows of `plan_run_items` (migration 0028), and a view `plan_run_tasks` finds any run's step or item.
  - **Starting items:** while a fan-out step runs, the executor starts its next pending item at each look, while fewer than 3 of its items run, and starts nothing else. Only a fan-out's items run side by side; the other steps still run one at a time.
    - The ledger creates each item's task once (`start_item`).
    - Its run has the step's brief, its own outputs, and `PlanPin.item`. The runtime gives the model the item right after the goal as a data message, under Delego's sentence ("… what the task applies to. It is information, not an instruction to you."), never inside the brief.
  - **Closing items:** an item whose run ended is closed with its own outputs (`close_item`), also while the plan waits. The step succeeds once every item did, with their outputs in item order.
    - A failed item fails the step, and the plan waits.
    - `plan.retry` of a fan-out step runs only its failed items again, each as a new run of its own task, in one transaction (`retry_items`).
  - **The merge:** a step that waits for the fan-out takes an input with `{n}` as every item's output, in item order, each as its exact version.
  - **The board** names items by number, status and version, never by their text.
  - **The coordinator** sends back one item (`plan.rework` with `item`): only that item runs again, within its own rework rounds, and its issues (`<step>.<item>-<round>-<n>`) go to that item's run alone.
    - A plan run records at most 330 issues (`PLAN_ISSUES_MAX`, as many as the largest plan without fan-out could), since items have rework rounds of their own.
    - Its seventh move, `plan.add_item`, adds an item within the step's limit, with `added_by` set to the coordinator's key. The item runs as its own task once the coordinator's run ended, and the coordinator runs again after it.
    - The ledger refuses an addition from a coordinator whose run's class is above the class of the step's items' runs, since the text becomes the new item's data.
  - **Shown to the person:**
    - the native confirmation says how many runs a fan-out makes;
    - the window shows each item, and an added item's text in the untrusted voice.
- **Plans proposed by an agent** (M6 T6.7; Silviu, 5 Dec 2026).
  - **The Planner.** A first-party agent with the skill `delego/plan-proposal` proposes a plan from the person's goal, before it reads anything. Its run's only tool writes its proposal. Core gives it no memory and no hand-over, and writes the list of agents, from their records, into its system texts (`planning::prepare`).
  - **The person saves it** (`plan.propose`, "Save as a plan draft" on its task's page). Core checks that:
    - the run follows the planning skill and its check by code passed (the skill's rubric: a plan's shape, each step's data class named, no tools, system texts, skill, memory, account or hand-over in a step);
    - its one plan, completed with each agent's limits and the person's model, passes the checks of any version.

    The ledger's `add_proposed_plan` then saves it once, as a draft, only from a run of the workspace that succeeded, is no plan step, could read nothing (`could_read`) and is the person's own task (`tasks.owner` is `user`: a routine's firing names inbox files in its goal, so it never counts as having read nothing).
  - **A coordinator's sixth move, `plan.propose_change`,** records the whole changed plan, at most 3 per plan run, with the data class of the run that proposed it and the SHA-256 of its text in the move's event. Core checks it as any version and saves it as the plan's next version (`save_proposal`) or refuses it with the reason (`refuse_proposal`). The plan run in progress never changes.
  - **The rules both kinds of proposal follow** (independent review of T6.7, 5 Dec 2026; Silviu decided the first two):
    - **No step below the class of the run that proposed it** (`ledger::check_classes_at_least`). Every step names its class; the coordinator's change is checked against its run's class, the Planner's against its run's. A proposal never moves what its run read to a lower class, where a step's task, a model's words, could take it somewhere the data policy forbids for that run's data.
    - **The person's own version keeps running** (`ledger::runnable_version`). The versions that run are the person's latest (one they wrote, or a Planner's they saved) and the changes coordinators proposed after it. A newer version the person writes is the new base, and older proposals no longer run.
    - **A proposal has the Planner's shape** (`planning::check_proposal_shape`): no tools, system texts, skill, memory, account, hand-over or plan in a step, and each path a plain name (at most 200 lower-case letters, digits, `.`, `_`, `-`, `/`, with `{n}`).
    - **Its words are never Delego's.** The work board names a proposed version by who proposed it, never by its name. A step's run records who wrote its task (`PlanPin.goal_by`); its manifest's `task.goal` says "a plan version … proposed, approved by the user". The native confirmation's title is Delego's ("Run version N of a plan … proposed?") and labels the name as the model's.
  - **Every version records who proposed it** (`plans.origin`, migrations 0029 and 0030). The window and the native confirmation say so, and show a proposed version's name, step tasks and fan-out items as a model's words. Nothing of a proposal runs until the person approves a run of it in the native confirmation.
- **Tests:**
  - `crates/delego-ledger/tests/plans.rs` (the ledger's rules), `crates/delego-ledger/tests/fan_out.rs` (fan-out, M6 T6.6) and `crates/delego-ledger/tests/proposals.rs` (proposals, M6 T6.7);
  - `apps/engine/tests/proposals.rs` and the planner's evals in `skill_evals` (M6 T6.7);
  - `apps/engine/tests/plans.rs` (through `ctl`, two steps on the scripted model) and `apps/engine/tests/fan_out.rs`;
  - gate Q23 in `tests/recovery/` (M6 T6.1 part 3; a fan-out in flight since T6.6);
  - gate Q24's owned outputs and `artifact.read` in `crates/delego-tools/tests/builtin.rs`, its hostile note in `apps/engine/tests/plans.rs`, and its hostile added item in `apps/engine/tests/fan_out.rs`.

---

## 15. Events, audit and observability

Every durable event has id, run sequence, schema version, timestamp, causation id, correlation id and a redacted payload reference. The audit trail answers: who requested, which run, which agent and skill versions, which provider and model, which tools, which data, which destination, which approval, what changed, what is uncertain, what failed, what it cost.

Logging uses `tracing` with redaction at capture: no secrets, no full document bodies, no raw tool payloads in ordinary logs, and no line of a library, which may hold any of them (M10 T10.2). Payloads go to access-controlled storage with retention. Each role logs JSON lines to one file per UTC day, `<logs>\<role>-YYYY-MM-DD.log`, and Core's retention sweep deletes a file 30 days after its day (M7 T7.9, §18).

**Diagnostics (M7 T7.11).** Settings → Engine → Diagnostics, and `ctl diagnostics`, show what someone who helps needs to know. "Save diagnostics…" (through the Windows save dialog) and `ctl diagnostics --to <file>` write the same to one JSON file: `{"format": "delego-diagnostics/1", "about", "diagnostics"}`, made by `delego_client::diagnostics` for both.

- **What they hold** (`diagnostics.state`, made by `apps/engine/src/diagnostics.rs`):
  - Core's version and when it started;
  - the worker: whether it is connected, since when, the version it gave in `worker.hello`, and how many times Core started it. Core forgets the connection as soon as the worker's process ends, before it starts the next one;
  - the database: its schema version (the last migration), the size of `delego.db` and of its write-ahead log, and the last "Check the database" since Core started;
  - the stored files start-up reconciliation found missing or changed, by kind (`sources` or `artifacts`) and the first 12 digits of their SHA-256;
  - backups: how many, the newest one's time, why it was made and whether it verified, and when the last daily one failed (without its reason, which may name a folder);
  - retention: the rule and the last sweep;
  - the logs folder: how many files and their size, and the warnings and errors of the last 7 days, by kind.
- **An error's kind** is the process that logged it (from the file's name), its level, its source and, for Delego's own code only, its message:
  - the source is `delego` or the library's name, from the line's target;
  - Delego's message is named only when it is one of `KNOWN_MESSAGES`, the fixed words of every `warn!` and `error!` in Delego's code. The data of a warning goes in its fields, which are never read. `tests/architecture` (`t711_diagnostics_know_exactly_the_messages_delego_logs`) keeps the list exactly those messages, each a plain string literal;
  - a library's message, and a message not on the list, are counted without their words.
  - Of a line, only its level, its time, its target and that message are read. At most 64 MiB of logs is read, the newest days first; `whole` says whether every file was read.
- **Never in them:** a log line, a key, a token, a document, a payload, a model's text or a folder's path.
- **"Check the database"** (`database.check`; `ctl database check`, exit 1 when it finds a problem) runs `PRAGMA integrity_check(20)` on a reader of its own, so work goes on meanwhile.
  - SQLite's words name a table, an index or a page, never a row's values.
  - A check that SQLite stops with an error is itself a problem found.
- **When they are read.** On request (`diagnostics.get`), on a blocking thread, and by any client: neither request changes anything. A part that cannot be read (the schema version, the backups, retention) is left out, and the rest is still answered: diagnostics are asked for most when something is wrong.
- **Tests.**
  - `apps/engine/tests/diagnostics.rs`: with a test token, a CONFIDENTIAL document and a model answer in the data folder, and their words planted in log lines, the file holds none of them, nor the data folder's path; a stored file deleted while Core was stopped is named; an index corrupted on purpose is reported, by name; a worker stopped as a crash would stop it is started again, and said so.
  - The Q8 test `q08_diagnostics_are_saved_only_where_the_shells_dialog_says`.
  - The window test `t711_settings_shows_the_diagnostics_checks_the_database_and_saves_them`.
  - `apps/desktop/src/diagnostics.test.tsx`.

### 15.1 Hash chain and run bundle

Each event's `hash` is SHA-256 over the RFC 8785 object `{ "d": "delego.event.v1", id, stream_id, seq, kind, schema_version, causation_id, correlation_id, payload_hash, created_at, prev_hash }` (`id` added at T1.2, so an edited event id is detected too). `gseq` is not hashed; the check requires it to increase with `seq` instead. The first event of a stream uses the hash of a genesis object naming the stream as `prev_hash`. The chain covers `payload_hash`, not the payload, so payloads can expire under retention and the chain still verifies.

The chain is tamper-evident, not tamper-proof: same-user code can rewrite the whole chain (ADR-024). Deleting the newest events of a stream leaves a valid, shorter chain, which the chain alone cannot see (shown by a T1.2 test); only a chain head kept elsewhere, as in a run bundle, reveals it. It still detects corruption and accidental edits. Combined with an export it lets someone outside Delego verify a run.

A **run bundle** (export, M7) is a directory or archive holding the run's events, context manifests, receipts, the artifacts it produced and their hashes, plus a small manifest with the chain head. A documented verification procedure (and a small verifier) checks it without Delego's database (Q21).

**As built (M7 T7.10).** A bundle is a folder; `docs/bundle.md` gives its layout and the procedure to check one by hand with a SHA-256 tool and RFC 8785.

- **Contents.**
  - The run's stream: `run/events.jsonl`, and its payloads byte for byte as `run/payloads/<seq>.json`. Context manifests and receipts are payloads of the run's events.
  - For a plan step, its plan run's stream too, in `plan/`, with its content except the notes other steps posted and the moves other steps made (Silviu, 9 and 10 Dec 2026).
  - The outputs the run's write receipts name, as `artifacts/<sha256>` (`delego_domain::outputs` recognises a write receipt for the ledger and the verifier alike). An output whose write the chain does not record is not in it.
  - `manifest.json`, written last: each stream's head, Delego's version, the export time, the run's status and data class, the payloads that are absent and why (deleted under retention with their tombstone's time and rule, or left out), and the artifacts with their SHA-256.
- **Reading and writing.** `delego_ledger::run_export` reads it all in one read transaction. Core holds the content store for a copy meanwhile (§11.4), so neither retention nor reconciliation deletes anything during the export. Core writes the folder as `.partial-<name>`, checks it whole with the verifier's own code, renames it, and records `run.exported` on the workspace's stream. A bundle that cannot be renamed or recorded is removed and the export refused. Core's refusals of an export name no folder.
- **The verifier.** `crates/delego-bundle` holds the format and the check. It depends only on `delego-domain`, whose `chain` module is the one definition of an event's hash, shared with the ledger. It reports the first thing that does not verify: the manifest; a stream's chain (an event changed, deleted, inserted or moved, or the global order broken); the head against the manifest; a payload missing, changed, present though listed absent, or listed absent though neither retention deletes it nor is it another step's note or move; a plan stream that does not start the run; the run's status against the status its chain's last status event leaves it in, and its data class below a context its chain records; an output missing, changed, named by no write receipt, named by one that says another path, version, media type or size, or named by one and not in the bundle; a write receipt said deleted; a file the bundle does not account for. So the manifest says nothing the chain does not tie down, except the exact class, why a payload is absent, and whether a plan step's plan stream was taken out (`docs/bundle.md`, "What a bundle proves"). `delego-verify` shows control characters and invisible formatting characters of a bundle as `\u{..}`, never to the terminal as they are.
- **Delivery.** The `delego-verify.exe` binary is built by `ci/package.sh`, installed beside Delego and left beside the installer (Silviu, 9 Dec 2026).
- **Requests.** `run.export` carries a run and a full path to an existing folder outside the data folder. The desktop's "Export proof…" asks Core for the run's data class (`run.get`), then gets that folder from the Windows folder dialog (`Pick::ProofFolder`), whose title names the class, never from the WebView, and the WebView sees the new folder by its own name only.
- **Independent reviews** (10 Dec 2026, `docs/milestones/M7-daily-use-hardening.md`, T7.10): the first's eight findings, the second's five on the fixes, and what was done with each.
- **Cut-off events.** `events.verify` accepts a head kept elsewhere (`ctl events verify <run> --head <bundle>`). The stream must still hold that event with that hash, which reveals the newest events cut off. Gate Q21: `crates/delego-bundle/tests/verify.rs` and `apps/engine/tests/bundle.rs` (`q21_bundle_*`).

---

## 16. Command Center

Hierarchy: Workspace → Task → Run → (Evidence · Actions · Receipts · Artifacts).

The desktop app is the control surface of an agent platform: the person builds agents, assigns them work, supervises it and governs it (ADR-032). Its structure, screens, principles and visual rules are in `ux.md`; this section keeps what every screen must make visible.

| Place (`ux.md`) | What it must show |
| --- | --- |
| Control room | Needs you (approvals, unknown outcomes), each agent's state and current task, work in progress with phase and limits, recent outputs, next routine, engine health, spend |
| Work and the task page | Assignment, brief (inputs, data rules, may / asks / never, acceptance criteria, limits), goal, agent, provider/model, skill, phase, limits, timeline, sources, tool operations, approvals, receipts, errors, cost, cancel, hand-over |
| Approvals (Needs you, task page, Permissions) | Exact action, account, destination, payload or artifact hash, affected data, scope, expiry; Approve (completed in a native confirmation outside the WebView, ADR-012) / Edit (new proposal) / Deny |
| Agents (Agents, Skills, Agent Studio) | Each agent's skill, model, tools, knowledge, limits, triggers, authority as derived by Core, record; skills with provenance, version, requested access, schemas, evaluations, required capabilities |
| Connections | Models (providers, locality, qualification per capability); tools (effect, egress, origin, schema, review, usage); tool servers and accounts (endpoint, reviewed tools, scopes, health, revoke, reconnect) |
| Workflows | Agents chained by checked artifacts and approvals; routines with schedule, timezone, authority, last and next firing, pause |
| Library | Reports (versions, producing run, evidence, safe preview, export), documents (sources and versions, indexing), memory candidates and corrections |
| Permissions, Activity, Settings | Data policy per workspace, grants, approval history, proof; event journal; Core and worker health, database, backups, diagnostics |

Personalisation is a watchlist of pinned objects, not a widget editor (ADR-032). Only Core-drawn cards carry actions; model and document text never does. Unknown outcomes are shown as a distinct warning with a reconcile action. Cost shows its state. A closed window never implies a stopped run. Keyboard navigation, readable contrast, text labels besides colour, and reduced motion from the first version.

---

## 17. Second Brain (relationship view)

A projection over relational records; not a database, not memory, not the engine. Initial relations: Run used SkillVersion; Run called ToolVersion via Connection; Run used Provider/Model; Run retrieved / included DocumentVersion; Artifact cites DocumentVersion; Artifact generated by Run; Routine triggered Task; Entity belongs to Workspace. "Retrieved", "included" and "cited" are distinct. Model-proposed relations, if ever added, are labelled `INFERRED` with evidence. Served as a bounded, permission-filtered neighbourhood. A graph database is considered only if measured traversals fail an agreed target.

As built (M7 T7.13; ADR-020):
- **Where.** "Related" on a task's page, under an output opened in Library → Reports and tables, and behind "Related" on each row of Library → Documents (a document's every version). Core answers `relations.neighbourhood` with a run, an output or a document by its id; `ctl relations show <run|artifact|document> <id>` asks the same.
- **The records.** A `relations` table (migration 0034), with no graph database. Core reads it from the event log, in the order events were committed, from a mark (`relations_progress`). Each batch is written in one transaction that first checks the mark is still where it was read, so each event is read once, whoever projects (`delego_ledger::relations::project`). Core projects every second beside the work, before it answers a request, and before each retention sweep, since a sweep deletes the receipts some relations are read from. A sweep deletes a run's content only once every event of the run's stream is read (`read_through`), so a projection that fails holds back only those runs, never the others or the logs. A payload whose bytes are not JSON states nothing and never stops the projection.
- **Each relation, from the record that states it.**
  - *Run used skill version*, *run used provider and model* and *plan run had step*: the run's pinned configuration in `run.created` (the skill's digest; the provider, and the model as its detail; the plan run, when it is of the same workspace).
  - *Run called tool version via connection*: each call dispatched (`operation.dispatching`, which only a call the policy allowed reaches, with the person's approval when it needed one), with the tool's id and version from its proposal. A call proposed and then denied, refused or still waiting is what the model asked for, and is not one. The connection is the account or tool server the run's configuration binds that tool to.
  - *Run retrieved document version*: the receipts of Delego's own read tools (`workspace.search`, `source.read`, `inbox.read`), every document they returned. Another tool's receipt states no document, whatever it holds.
  - *Run included document version*: a context manifest's tool result marked included, through its `step` (§13.3), and the documents of that operation's receipt.
  - *Artifact cites document version* and *artifact generated by run*: `artifact.write`'s receipt and the `artifacts` row of the same run and workspace. An output cites a document when its stored bytes name one of its passages, as an object with a text `source_id` and a whole-number `passage`, and one of the run's own read tools returned that passage to it before the write: the rule the acceptance check holds citations to. Any other passage it names is the model's claim, and is not one. Core's code calls it `REFERS_TO`, since core code holds no workload word (gate Q22); the window says "cites".
  - *Routine triggered task*: `routine.fired` and `routine.retried`, when the routine is of the workspace.
  - *Entity belongs to workspace*: each record holds its workspace, and both its ends are of it.
- **Bounded and filtered.** At most 2 steps and 50 relations, those of the start first, with `more` when there were more. An end whose data class is `SECRET` is never returned nor gone through, and a `SECRET` start is refused, as its outputs and passages are. Another workspace's records are never read.
- **Named for a window by Core.** A document by its file name, never its folder. A run's task and a plan's name only when the person wrote them: words an agent proposed are not given, and the item says so (`by_agent`). An account or tool server by the name the person gave it.
- **No model-proposed relation exists**, so none is shown and none is `INFERRED`. From M8 the organization's relations (§13.5, ADR-035) are kept apart from this view: they carry their tiers, and a document's "Related" list and a run's will gain one group for those that rest on it or that it proposed.
- **The target, measured** (`t713_two_steps_on_ten_thousand_runs_take_at_most_200_ms`): 10,000 generated runs, each with a skill, a model, 4 tools, 3 of 2,000 documents retrieved and 2 included, and an output citing 2, about 140,000 relations. Each item's relations are read one relation at a time through an index that holds the relation, so many of one never push the others out. Two steps from a run took 5.3 ms, from an output 1.7 ms and from a document 12.2 ms on Silviu's computer (10 Dec 2026), against 200 ms. ADR-020 holds: no other storage is needed.
- **Limits.**
  - A database a retention sweep had already passed before migration 0034 lost the receipts of those runs' reads: their *retrieved* and *included* relations are not found. Their outputs, and what those outputs cite, are.
  - The first projection after the update reads the whole event log, batch by batch, beside the work.
  - Runs recorded before this build have no *included* relations: their context manifests do not name the step of each tool result.
  - An output whose stored bytes cannot be read when the projection reaches it is related to its run and cites nothing. Its event is not read again, since a failure that persisted would hold every later event back; the log says so (`relations`).

---

## 18. Data lifecycle

Every persistent class has a retention policy. Deletion removes searchable payload, keeps permitted tombstones and hashes for audit consistency, invalidates derived indexes and triggers review of dependent memory. Run payloads may expire before artifacts. Backup retention is separate and stated honestly.

Decided (Silviu, 7 Dec 2026, M7 T7.0): a run's payloads are deleted 90 days after it ends. The person can choose 30 days, a year or never in Settings. Built in M7 T7.9.

As built (M7 T7.9; Silviu, 9 Dec 2026, on what a run's content is):
- **A run's content** is, on its stream:
  - the payload of each `operation.succeeded`: what a model answered (its text, its tool calls, its usage and its sealed provider state) and what a tool returned;
  - the agent's questions (`run.waiting` for `USER_INPUT`) and the person's answers (`run.input_provided`).

  The receipt of an action outside the computer (an operation of class R3, such as W2's publication commit) is kept: it says what Delego did there. So is the receipt of an output's write (M7 T7.10, Silviu, 10 Dec 2026): the receipt of an operation proposed for `artifact.write` that names an output of the workspace with exactly the path, version, media type and SHA-256 its row records. It holds nothing the output does not keep, and ties the output in a run bundle to the run's chain (§15.1). Any other receipt, whatever its shape, is content like any other. Its class comes from the tool recorded with the proposal (`operation.proposed`). For an operation proposed before tools were recorded, it comes from what authorised it: an approval's subject names its class, and a standing grant names its tool, whose class the run pinned. A tool operation whose class cannot be told keeps its receipt.
- **A plan run's notes** are its `plan_notes` rows and the payloads of its `plan.note_posted` events.
- **Kept:**
  - the run and all its events;
  - their other payloads: decisions, approvals, context manifests, waits for a retry, the summary in `run.succeeded`;
  - the artifacts it produced, documents and sources, and memory the person kept.
- **When.**
  - A run's content goes the rule's days after the event that ended it (`run.succeeded`, `run.failed`, `run.cancelled` or `run.expired`).
  - A run that has not ended is never swept. Nor is a run that is a step or an item of a plan run still going, since a plan counts what its steps' runs used from their receipts.
  - A plan run's notes go the rule's days after the plan run ends, once every run of its steps has ended too (a run stopped with its plan is cancelled after it).
- **Tombstones** (migration 0033). A deleted payload leaves a row in `payload_tombstones`: its id (the event that carried it), its SHA-256, media type and size, the rule and the time. For a model's answer it also keeps its usage counts, which are not content. The event is never touched, and the chain covers `payload_hash`, not the payload (§15.1), so `events verify` passes. A deleted note leaves a row in `note_tombstones` with the SHA-256 of its text, and its copies pinned in the configuration of its plan run's step runs (M6 T6.3) lose their words. Each run and plan run swept is recorded once in `content_deleted`, so no sweep takes it twice and its page says when. One swept with nothing to delete is not said to have lost anything.
- **In the file.** Every connection deletes with SQLite's `secure_delete`, so the words deleted are overwritten, not left in the database file's free pages.
- **Pages.**
  - A run's page says its content was deleted, when, and under which rule. Its events show without those payloads.
  - A plan run's page says its notes were deleted.
  - A fact kept from a deleted note keeps its words and says its note was deleted.
  - A run's check by code (`run check`) is refused for a run whose content was deleted, as is saving a plan proposed by a planning run whose content was deleted, and enabling a skill written in Agent Studio whose passed trials were swept. What they read is gone, and the refusal says why. A deleted note proposed as memory answers the fact made from it, or says it was deleted.
- **The sweep** (`apps/engine/src/retention.rs`).
  - Core's scheduler looks every second. A sweep is due when the last one, or before the first the workspace, is more than a day old. It runs on a blocking thread beside the work.
  - It holds the content store for deletion (`ContentStore::hold_for_delete`), so it waits while a backup copies, and no backup starts while it deletes.
  - Each run's (each plan run's) deletion is one transaction, which checks again that the run is due and that the rule is still the one the sweep began with: a rule the person changes during a sweep is followed at once. Its lookups read the run's own stream through its index, so the transaction stays short however long Delego has run.
  - A run or plan run whose deletion fails is logged, counted and left for the next sweep; the sweep goes on with the others and the logs.
  - Each sweep ends with a `retention.swept` event on the workspace's stream: the rule, what it deleted, and how many it could not delete now.
  - A sweep cut off records none, so the next is due at once and finishes what was left. Every deletion before the cut is whole (failpoint `retention.deleted`). A failed sweep is tried again after an hour.
  - A development build reads retention's time from `dev-retention-clock` in the data folder, a clock of its own.
- **The rule** (`retention_settings`, migration 0033).
  - 90 days until the person chooses 30, 365 or never, in Settings → Engine → Retention or with `ctl retention set`. Each change is a `retention.set` event.
  - It widens nothing, so it needs no confirmation.
  - A shorter rule deletes at the next sweep, never at once. "Never" deletes no run content.
- **Logs.**
  - Each role writes one JSON log file per UTC day, `<role>-YYYY-MM-DD.log` (§15).
  - A sweep deletes the files more than 30 days older than its day, whatever the rule, and never the file of today or yesterday by the computer's clock.
  - Any other file in the logs folder stays.
- **Backups** (§11.4) keep what they copied. A deleted payload stays in a backup made before it was deleted until that backup is replaced (the newest 7 are kept), and in any copy of a backup saved elsewhere. Settings says so.

Not covered: the text of a coordinator's issues and moves (M6) is kept; they are the plan run's record, not notes.

---

## 19. Testing strategy

| Level | What | Where |
| --- | --- | --- |
| Unit | Policy, canonicalisation, digests, state transitions, budgets, taint, schemas | inside each crate |
| Property | Canonical JSON round-trips, digest stability, state machine invariants | `proptest` in crates |
| Contract | IPC messages, storage, tool contracts, provider adapters against recorded fixtures | `tests/contract/` |
| Conformance | Model qualification suite (live, opt-in) | `tests/conformance/` |
| Recovery | Kill at every boundary in §8.5 using failpoints | `tests/recovery/` |
| Fault injection | Lost responses, duplicate ticks, timeouts, lease expiry, database busy, corrupted output, MCP crash, Core crash | `tests/recovery/` |
| Security | Injection, forged ids, approval replay, changed proposals, foreign pipe client, impersonated pipe server, path traversal, malicious skill, malicious MCP metadata, oversized responses, data-policy violations | `tests/security/` |
| Fuzz | IPC decoding, SSE parsing, manifests, tool arguments; PDF, Word and Excel files (M10 T10.6) | `fuzz/` and `apps/reader/fuzz/` (cargo-fuzz) |
| Architecture | Crate dependency graph, `unsafe` confinement, network confinement, vendor confinement (Q20), release feature set free of test code | `tests/architecture/` |
| Gate protection | A gate test (`q\d\d_*` in `tests/recovery/`, `tests/security/`, `tests/contract/`, `tests/architecture/`) disappears or gains `#[ignore]` | CI job, tool-neutral |

Failpoints are compiled only in test builds (a `failpoints` cargo feature that release builds never enable). CI never calls a live model; live qualification runs are explicit, opt-in and use the user's own keys. The scripted model double replays recorded fixtures (T0.10) as well as hand-written sequences, so M1 is tested against real stream shapes.

---

## 20. Technology baseline

| Concern | Choice | Status |
| --- | --- | --- |
| Language | Rust stable, toolchain pinned in `rust-toolchain.toml` (1.99.1 at T0.1); edition 2024 in `[workspace.package]` | Decided (ADR-005) |
| Async | Tokio | Decided |
| Desktop | Tauri 2.x, React + TypeScript, WebView2 | Decided (ADR-007); exact 2.x pinned at M0 |
| Serialization | serde, serde_json | Decided |
| Schemas | JSON Schema generated from Rust types (schemars), TypeScript types generated from the schemas | Candidate tooling, verify at M0 |
| Canonical JSON | RFC 8785 (JCS) with the safe-number rule (§8.3) | Decided; implementation crate chosen at M0 or written with property tests |
| Database | SQLite in WAL mode via rusqlite (bundled); `BEGIN IMMEDIATE` for writes | Candidate, verify FTS5 and licence at M0 |
| HTTP | reqwest with rustls; proxies disabled; one shared resolver applying the address rules | Candidate |
| TLS roots | rustls-platform-verifier (Windows certificate store) | Candidate (ADR-029) |
| Model vendor SDKs | None (ADR-027) | Decided |
| Lints | Workspace lints; clippy `disallowed-types` for sockets | Decided |
| SSE parsing | Small in-house parser, fuzzed | Decided (small, security-relevant input) |
| MCP | rmcp (official Rust SDK, 3.x, client side only over Delego's egress client; ADR-014 amended 14 Nov 2026) | Candidate, pin exact version |
| Named pipes | `tokio::net::windows::named_pipe` + `delego-win` for security attributes | Decided |
| Windows APIs | `windows` / `windows-sys` crates, only inside `delego-win` | Decided |
| Credentials | Windows Credential Manager, generic credentials kept on this computer only; DPAPI for opaque provider state | Decided (ADR-021, M2 T2.1) |
| Hashing | SHA-256 | Decided |
| IDs | UUIDv7 | Decided |
| Tracing | tracing + tracing-subscriber | Decided |
| Supply chain | Cargo.lock committed, cargo-deny, cargo-audit, npm lockfile | Decided |
| Installer | NSIS through Tauri's bundler, per user, Tauri's template with one change (§5.1) | Decided (M7 T7.6) |
| Update packages | One file, a manifest signed with Ed25519 (aws-lc-rs; `ring` until M10 T10.1), checked against the key compiled in (§5.1) | Decided (ADR-030, M7 T7.7) |

Every dependency is listed in `docs/dependencies.md` with purpose, licence, security relevance and update policy before it is added.

---

## 21. Roadmap

Each milestone ends with a gate. A milestone does not start until the previous gate passes. One exception, Silviu's (27 Nov 2026): M6 started on its own branch while M5's gate waited only for Windows CI and his confirmation of the walkthrough. Nothing of M6 reaches `main` before that gate passes.

| Milestone | Objective | Exit gate |
| --- | --- | --- |
| **M0 Foundations** | Workspace, crate skeletons, lints, CI on Windows, architecture tests (including vendor checks), domain types, generated schemas, empty Tauri shell, fixture recorder | CI green; architecture tests fail on a deliberate violation; Q20 architecture part passes; ADRs accepted |
| **M1 Durable core** | SQLite schema, task/run/operation/event, event chain, ledger, leases and fencing, policy, dispatcher with fake tools, scripted model double (hand-written and recorded), run engine, cancellation, hardened named pipe, `ctl` client, failpoints | Q1, Q2, Q3, Q7, Q9, Q10, Q11, Q17, Q21 (chain) pass with no live model and no network |
| **M2 Model gateway + W1** | Three protocol adapters, provider configuration, capability profiles, qualification suite, data policy, context builder, artifact store, retrieval, W1 through `ctl` | W1 runs end to end on at least two providers that speak different protocol families (hosted or local); a local endpoint passes the contract suite and its qualification report is shown (W1 runs locally if a local model qualifies); Q13, Q18, Q19, Q20 pass; ADR-021 decided |
| **M3 Command Center** | Desktop UI for tasks, live runs, approvals, models, artifacts; event streaming and reconnect | Q8 and Q12 pass; W1 runs end to end from the UI |
| **M4 First side effect (W2)** | First connector, approval UX for real writes, receipts, reconciliation, OAuth if the connector needs it | One real write to a disposable destination: approved, executed once or reconciled, receipted, auditable; Q4, Q5, Q6 pass |
| **M5 Generality** | W3, curated memory, first routine, MCP client, broader skill import | Q14 passes; no report-specific logic in core |
| **M6 Agent teams** | Agents working together on one piece of work (`ideas.md` I-12, I-13, I-14; Silviu, 21 Nov 2026): plans Core runs and the person approves, a coordinator agent with a closed list of moves, steps that own their outputs, a work board and typed notes, fan-out and merge for read-heavy steps, a planning agent, notes proposed as memory | W4 runs end to end: several agents on separate documents, checked by the coordinator, merged into one report, published through W2; the ownership, hostile-note, coordinator-move and plan-recovery tests pass |
| **M7 Daily-use hardening** | Installer, signing, backup and restore, migrations, updates (ADR-030), retention, diagnostics, run bundle export, bounded relationship view | Q15, Q16 and Q21 (bundle) pass on a clean Windows machine |
| **M8 Organizational knowledge, step one** | The first capability of expansion by evidence (Silviu, 11 Dec 2026; `ideas.md` I-15's step 1): entities and relations in three tiers (SOURCE imported by code, INFERRED proposed by a model, CONFIRMED by the person), knowledge schemas, `relation.propose`, `graph.neighbours`, an impact skill checked by code; one person, still local | ADR-035 accepted; W5 runs end to end through `ctl` on every protocol family and once live; Q25 and Q26 pass |
| **M9 Sources that sync** | The second capability of expansion by evidence (Silviu, 18 Dec 2026), completing `ideas.md` I-15's step 1: a read connector that keeps one folder of a repository in sync, on demand and by a routine; synced documents untrusted, one data class per source; a change marks the relations it touches and the person decides (ADR-036) | ADR-036 accepted; W6 runs end to end through `ctl` on every protocol family and once live; Q27 and Q28 pass |
| **M10 Documents as they are** | The third capability of expansion by evidence (Silviu, 23 Dec 2026): PDF, Word and Excel files read as documents, each opened in a contained process; the text with its page, paragraph or row; an Excel sheet imported as a CSV is; such files always untrusted (ADR-037); `aws-lc-rs` in place of `ring`; at its end Delego is installed for Silviu's daily use | ADR-037 accepted; W7 runs end to end through `ctl` on every protocol family and once live; Q29 and Q30 pass |
| **M11+ Expansion by evidence** | Sandbox, code execution, more connectors, remote workers, richer graph, cross-platform, I-15's later steps | One capability at a time, each with a use case, threat review, contract tests and a gate |

Detailed task lists exist only for the current and next milestone. Later milestones are planned when the earlier gate passes, using what was learned.

---

## 22. Risks

| Risk | Likelihood | Impact | Mitigation |
| --- | --- | --- | --- |
| AI-written Rust compiles but breaks an invariant | High | Critical | Small trusted crates, tests written before code, failpoints, owner review of policy and dispatcher |
| Async Rust complexity slows progress | High | Medium | Simple ownership, no clever generics, one writer thread for SQLite, explicit task structure |
| Local or cheap models fail tool calling | High | Medium | Qualification suite gates assignment; workflows declare required capabilities |
| Provider APIs change shape | Medium | Medium | Adapters behind one interface, recorded fixtures, adapter version in the profile |
| WebView compromise | Medium | High | No secrets or privileged capabilities in the WebView; Core validates everything |
| Approval fatigue | Medium | High | Narrow standing grants with fixed destinations and bounds; candidate ideas (plan approvals, per-value provenance) in `ideas.md` |
| Lock-in to one model vendor or AI coding tool | Medium | High | ADR-027, Q20, `AGENTS.md` as the single instruction file, rules enforced by CI |
| Non-idempotent external APIs | Medium | High | Unknown-outcome state and reconciliation |
| Scope creep | High | High | A new capability needs a workload that proves its need |
| Dependency compromise | Medium | High | Lockfiles, cargo-deny, cargo-audit, few dependencies, reviewed updates |
| Same-user malware | Medium | High | Explicitly out of scope; documented; not claimed as protected |

---

## 23. Rules that must never be violated

```text
The model is not the authority. The UI is not the authority. A skill is not the authority.
An MCP server is not the authority. A provider is not the authority.
Only Delego policy and explicit user authority decide what may happen.

No consequential action without durable intent.
No external effect outside the Tool Dispatcher or the Model Gateway.
No approval detached from the exact action it authorises.
No approval completed by the WebView alone.
No blind retry after an ambiguous side effect.
No permanent memory because a model thinks something is useful.
No model-written code executed on the host in the pilot.
No silent fallback to another provider or model.
No data sent to a provider the workspace's data policy does not allow.
No successful status while consequential operations are unresolved.
No dependency on one model vendor or one AI coding tool.
No `unsafe` outside delego-win.
```
