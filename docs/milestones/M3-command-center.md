# M3 — Command Center

Status: **current milestone** (started on 7 November 2026 by Silviu's decision, while one M2 gate item waits for Gemini's free quota: see "M2 left open" below; task list written from `architecture.md` §16 and what M2 taught us)
Objective: a desktop application in which the user submits tasks, follows runs live, decides approvals, and sees models, skills, documents and reports, with W1 running end to end from it. The WebView holds no authority (ADR-008): it asks, the shell and Core decide.

Gates to pass: Q8 (desktop isolation), Q12 (UI recovery), and W1 end to end from the UI (`architecture.md` §21).

Rules for this milestone:

- The WebView is untrusted. It gets no filesystem, shell, HTTP or opener permission, no secret, no database handle and no raw path. Every command it can call is listed in the capability file and validated in the shell and again in Core, as if it came from an attacker.
- The shell talks to Core only through the named-pipe protocol (`delego-protocol`), never through the database.
- An approval is completed only with the native confirmation the shell shows from Core's canonical record (ADR-012); the WebView can request a decision, never complete one. Release builds have no other way.
- Content from runs (reports, documents, model text) is shown as text or Markdown with HTML disabled; no link opens without the user confirming its full address.
- UI and Tauri facts come from their current documentation or docs.rs, never from memory; every new crate or npm package gets its `dependencies.md` row and passes `cargo deny` / `npm audit`.
- Accessibility from the first screen: keyboard navigation, readable contrast, text labels besides colour, reduced motion (`architecture.md` §16).
- CI budget as in `AGENTS.md`: one push per finished task; UI checks that take long stay local.
- Each screen ends with Silviu trying it: flows and wording are his call, the tests are ours.

---

## M2 left open (finished in parallel)

- **W1 live on a second protocol family.** W1 succeeded live on DeepSeek (`anthropic-messages`, 7 Nov 2026). For `openai-chat`, `gemini-3.5-flash` qualifies over two or three days of Gemini's free quota (the qualification continues across sessions since 7 Nov). Each day the qualification is continued; when it is complete, W1 runs live on it, is checked with `ctl run check`, and the M2 gate item is ticked in `M2-model-gateway.md`. No spending beyond the $5 DeepSeek credit (Silviu). Progress: 22 of 90 calls on 8 Nov 2026; a second attempt the same morning made none, so this model's free quota is about 20 calls a day: about four more days.

---

## What M2 taught us (applied below)

1. **Every live step was a `ctl` command.** Adding a provider, enabling and qualifying a model, adding documents and skills, changing the data policy, checking a run: the UI makes these screens, with the same protocol messages (T3.6, T3.7).
2. **Providers stop for ordinary reasons.** Free quotas, overload, timeouts, a refused key: the UI says what happened in plain words and what to do (a qualification "paused, continues tomorrow", a run waiting for the provider), never just an error class (T3.6, T3.7).
3. **Entering a key was the hardest step for the user.** The console prompt was missed, and an identifier was saved instead of the key. A native dialog of the shell, outside the WebView, should store a key directly in Credential Manager and say whether it looks like the provider's key format, never showing it (T3.8).
4. **Acceptance is code.** `ctl run check` judges a run against its skill; the run screen shows its result and every problem, and citations open the passage they cite (T3.6, T3.9).
5. **Dates are derived, never typed.** A wrong date was written by hand into several documents. The UI shows local time from stored UTC; documents take dates from the clock.
6. **Process-level tests are looped.** Q12 kills and restarts the desktop process; it joins a suite run 20 times in a row, as the recovery and network suites do (T3.3, T3.10).

---

## T3.0 — Re-verify the UI stack

- The Tauri version in the lockfile, its command and event APIs, the capability and Content Security Policy format, and how a Rust shell shows a native confirmation window on Windows (a Tauri plugin used only by the shell, or a Win32 dialog in `delego-win`). Record each fact with its date in `sources.md`.
- How the shell is identified to Core's pipe (`architecture.md` §10.2: the client's executable must be Delego's own) and who starts Core when the desktop starts and it is not running.

Done when: `sources.md` has the facts; the choices that need a new dependency or a licence exception are put to Silviu before anything is added.

**Status (7 Nov 2026).** Done. `sources.md` has a new section (desktop shell and native dialogs), and the ACL behaviour was read in the Tauri 2.12.5 source because the documentation does not state it: once the app lists its commands in `AppManifest::commands`, every app command not granted by a capability is rejected; channels need no permission of their own. A Tauri 3 alpha now exists; M3 stays on 2.x. Silviu decided (7 Nov 2026), each as recommended:
- **Native windows in `delego-win`, no dialog plugin.** The confirmation is a task dialog (`TaskDialogIndirect`, `windows-sys`), the key is entered in the Windows credential prompt (`CredUIPromptForWindowsCredentialsW`), files and folders are chosen in the Common Item Dialog through the `windows` crate, the version already in the graph through Tauri. Not `tauri-plugin-dialog`, which brings `tauri-plugin-fs` and `rfd`.
- **`@tauri-apps/api` 2.12.4** (npm, exact) for `invoke` and `Channel`.
- **A new crate, `delego-client`**, holding the pipe client of `ctl` and the desktop (connect, check the server, frames), so both connect the same way. The crate matrix in `architecture.md` and `tests/architecture` changes with it at T3.1.
Not adopted: Tauri's isolation pattern (the reason is in `sources.md`). Who starts Core was decided at T1.9 (`architecture.md` §5.1): the shell, detached, with breakaway from the launcher's job when allowed.

## T3.1 — The shell as a Core client

- The shell connects to Core's pipe as a verified client (it checks Core's identity; Core accepts the desktop executable), with typed requests and answers from `delego-protocol`, reconnecting with backoff when Core restarts. Core is started by the desktop if it is not running.
- The client lives in the new crate `delego-client` and `ctl` moves to it (T3.0): the server check takes the executable it expects (`ctl`: itself; the desktop: `delego-engine.exe` beside it).

Done when: a test starts the shell's client against a real Core, survives a Core restart, and is refused by a Core of another executable.

**Status (8 Nov 2026).** Done. `delego-client` holds the server check (with its `q17_*` unit tests, moved from the engine), the frames (Core uses them too), `connect`, and `CoreLink`, the shell's link: a checked connection per request; Core started from beside the shell when none holds the pipe, as an independent process without a console window, at most once per request; backoff from 50 ms to 1 s for at most 30 s; a refused server starts nothing. `ctl` and the worker connect through it. The shell starts its link at launch; it passes `--data-dir` to Core when given one. Tests on a real Core (`apps/engine/tests/link.rs`, driven through `ctl link-probe`, a development-only command running the same link): Core started when none runs and again after it stopped, and it outlives the shell; the link keeps working across a restart done by someone else, also one still under way when it asks; `q17_the_shell_link_refuses_a_server_that_is_not_the_engine_and_starts_no_core`. Tried with the real `delego-desktop.exe`: it started Core, Core accepted it, and Core kept running after the window closed.
Found on the way and fixed: a second Core on the same data directory opened the database and ran the content store's start-up reconcile before it found the pipe taken, so it removed the running Core's writes in progress (seen in the new test). Core now takes the pipe first; a second Core exits with code 4 ("already running") and touches nothing (`a_second_core_on_the_same_data_directory_says_core_runs_and_touches_nothing`).

## T3.2 — The command surface

- A short, explicit list of Tauri commands, each typed and validated in the shell, each mapped to one protocol message; the capability file grants exactly these and nothing else. The commands are listed in `AppManifest::commands` in `build.rs`, so the runtime rejects any command the capability does not grant (verified in the source, T3.0); the frontend calls them through `@tauri-apps/api`.

Done when: the Q8 test calls every command with hostile input, calls commands that do not exist and plugins that are not enabled, and Core rejects what is invalid.

**Status (8 Nov 2026).** Done. Eighteen commands, one per protocol request (architecture.md §10.1), each passing one `args` object to `delego_client::shell`, which checks it (listed command, protocol body type, text rules, 64 KiB) and passes back only an answer of the expected kind or Core's typed error. `build.rs` declares the commands to Tauri; the capability grants exactly their `allow-<command>` permissions to the main window and nothing else. The desktop is now a library and a small binary, so the tests build the same app on Tauri's mock runtime; its test binaries embed a Common Controls 6 manifest (`tests/windows-test-manifest.xml`), without which Windows stops them before `main`. The frontend calls the commands through `@tauri-apps/api` (`src/core.ts`); the window shows Core's health. Gate Q8, command surface: `apps/desktop/src-tauri/tests/q08_command_surface.rs`, five tests through Tauri's real IPC handling into a fake Core that records what reaches the pipe (exactly the listed commands are granted; 22 unknown, plugin and core commands, remote origins and another window are refused by the ACL itself; over 200 hostile argument sets are refused before Core; each well-formed call reaches Core as one message of its kind; an answer of another kind is withheld), and `q08_core_rejects_what_the_shell_forwards_when_it_is_invalid` against a real Core. Each was seen to fail when the capability gained `core:event:default` or the goal check was removed. The release-tree architecture test now also refuses Tauri's `test` feature.

## T3.3 — Live events and recovery

- Subscription from the last seen `gseq`, replay then live (§10.4), reconnection, and a UI state rebuilt only from Core: closing or killing the window never stops a run or shows a false terminal state. Events reach the WebView through a Tauri channel, not Tauri events (T3.0): ordered, and no `core:event` permission.

Done when: the Q12 test kills the desktop during a run and reopens it: run state, pending approvals and events are reconstructed; the test joins a suite looped 20 times.

**Status (8 Nov 2026).** Done. Core answers a new `run.list` (every unfinished run, however old, and the 20 latest finished; `ctl run list`), tested in the ledger. The shell's `run_watch` passes a run's events through a Tauri channel and resumes after a lost connection from the last event it passed on; `run_list` and `run_watch` joined the command surface and the Q8 tests. The window keeps nothing between openings: it lists the runs, and for each asks the state, the pending approvals and every event from the first, and follows the unfinished ones live. Tests: `the_shell_watch_resumes_after_core_stops_and_loses_or_repeats_no_event` (`apps/engine/tests/link.rs`, a real Core stopped mid-watch, started again by the link; the events passed on are exactly the run's, in order, none twice) and gate Q12, `q12_a_desktop_killed_during_a_run_and_opened_again_shows_the_run_as_core_has_it` (`tests/integration/main.rs`): the real development desktop, read through Windows UI Automation, killed while the run waits for an approval and opened again; it shows the run's status, event count and pending approval as Core has them, no terminal state, and then follows the run live to `SUCCEEDED` after an approval decided elsewhere. `ci/ui-suite.sh 20`: 20 consecutive runs passed. CI runs the test once with the other engine tests (the rust job now installs Node and builds the frontend first).
Found later (T3.5): under the load of `check-all` the UI tests failed twice. First, every test window shared the app's one WebView2 profile, so killing one could blank the page of another; each window now gets its own (`WEBVIEW2_USER_DATA_FOLDER`). Second, a real gap: Core ended a watch at the run's terminal state, but the worker releases its lease in a later transaction (`run.lease_released`), so a live window could show one event fewer than Core had. Core now ends a watch only when the run has finished and no worker holds it, or its lease expired (`stream_complete`, tested on its own and seen to fail on the old rule); then two `check-all` runs and `ci/ui-suite.sh 20` passed.

## T3.4 — Approvals with the native confirmation

- The WebView sends only "decide approval `<id>`: approve or deny". For approve, the shell fetches the approval from Core and shows a native window with action, account, destination, payload or artifact summary, the start of the digest and expiry, rendered from Core's canonical record; Core accepts the decision only with the shell's confirmation for that id and digest. Deny needs no confirmation.
- The window is a task dialog from `delego-win`, linked only into the desktop (it needs the Common Controls 6 manifest Tauri embeds); its default button and Escape cancel.

Done when: the Q8 part passes: a simulated compromised frontend cannot complete an approval in the release configuration; an approval confirmed for one digest cannot complete another.

**Status (8 Nov 2026).** Done, as described in `security.md` §5.3 ("As built"). Protocol: `approval.pending` carries each approval's digest from its record; `approval.decide` carries `confirmed_digest`. Core decides by `may_decide` (`apps/engine/src/approvals.rs`) in every build: from the desktop, an approval only for its exact confirmed digest, a denial always; from the engine executable, nothing outside development builds. The shell's `approval_decide` renders the confirmation from Core's record and shows it as a task dialog (`delego_win::dialog`, linked only into the desktop: checked with `dumpbin`, the engine imports nothing from `comctl32.dll`), one at a time. The window shows Approve and Deny for each pending approval. Tests: the rule (each was seen to fail when an unconfirmed approval was let through), the rendering (spoofing characters, truncation, a contradicting or expired record), the desktop command through Tauri's IPC (cancelled: only Core's record was read; confirmed: the decision carries Core's digest; a digest from the WebView refused; an unknown id; one confirmation at a time), and with the real window: Approve in the WebView opens the task dialog, Cancel there decides nothing, Approve there lets the run reach `SUCCEEDED`. `ci/ui-suite.sh 20` (now Q12 and this test): 20 consecutive runs passed.

## T3.5 — Plan approvals: first use of ADR-031

- The capability intake for I-2 (approving a plan of exact actions in one decision): the fields of `ideas.md` (seen in, requirements, translation, already in Delego, cheapest way, tested by), from public sources only.
- Whether it is built in M3 is decided with Silviu after the brief: approving several digests at once changes the approval rule, so it needs its own ADR.

Done when: the brief is in `ideas.md` and Silviu has decided build now, later, or not.

**Status (8 Nov 2026).** Done. The brief is in `ideas.md` (I-2), from two public sources recorded in `sources.md` ("Plan approvals"). Translation: approving a plan written in words, which then permits what follows, is rejected (it binds to no digest, against ADR-012), and so is a reviewer model deciding approvals; rules that allow actions ahead of time are Delego's standing grants already; the compatible form is a declared list of exact actions approved together in one native confirmation, each digest still used once, which needs an approval to exist before its operation (an ADR amending ADR-012). Silviu decided: plain-language reasons now, in T3.6; plan approvals later, with their own ADR, at the first workload with two or more R3 actions in one run (W1 has none, W2 one per run).
Also during T3.5: a timing test of M2 (`crates/delego-tools/tests/builtin.rs`, a write past the time limit, and the inbox read like it) failed once under `check-all`: its second call had 200 ms for a new file, fsync and a commit. By Silviu's decision the margins are wider (first write held 3 s, limit 1 s); what the tests check is unchanged.

## T3.6 — Home, Run and Approvals screens

- Home: what needs the user (approvals, unknown outcomes), active and waiting runs with the reason in plain words, recent reports, engine health.
- Run: goal, skill, provider and model, phase, limits, live timeline, tool operations, approvals, receipts, cost, the report with clickable citations, the `run check` result, cancel.
- Approvals: the list and the decision flow of T3.4, each with the policy's reason in plain words, also in the native confirmation (T3.5, I-2 part a): an external side effect, or a run that read untrusted content sending data off the machine.

Done when: each screen works from real Core data, keyboard-only use works, and Silviu has tried it.

**Status (8 Nov 2026).** Built. Core gives what the screens need: `run.get` now carries the goal and what the run pinned (skill by id, version and digest, never the procedure text; model; classes; tools; budgets); `approval.pending` carries the policy's reason; new `artifact.list`, `artifact.get` (bytes read back and checked against their hash, `ContentStore::read`) and `passage.get` (the file's name only; secret data refused); `ctl artifact list|show`, `ctl passage show`. The shell filters every answer and event for the WebView (`for_webview`: no sealed provider state, no full file path). Screens: Home (what needs you, with Approve and Deny and the reason; unknown outcomes as a warning; the runs with their waiting reason in plain words; recent reports; the engine), Run (what it was given, model and tool calls and tokens against the budgets, cost marked unknown, the steps, the approvals, the report with each citation opening its passage, the code check, cancel, the timeline), Approvals (each with payload, account, digest start, expiry and reason). Every action is a button, so the keyboard reaches all of them; focus is outlined, reduced motion is honoured. The native confirmation says why too ("Why: …"). Tried on the live W1 run of M2 (DeepSeek): Home, the Run screen, a citation opening `analyst-note.md` passage 1, and the check passing, read through UI Automation. Found and fixed: a finished run showed "live" because a large batch reaches the channel after the command returned. Tests: the run view through `ctl` on a real W1 run (`a_finished_w1_run_is_shown_from_core_with_its_report_and_cited_passages`), the approval reason in the e2e path, the hash check of `ContentStore::read`, the WebView filter, the file name, and the new commands in the Q8 tests. Silviu tried these screens on 8 Nov 2026 in the T3.6a shell (the same functions, same data); the UI direction discussion that followed produced `ux.md` and ADR-032.

## T3.6a — UX foundation (ADR-032)

- The structure of `ux.md` §3: the rail (Operate, Build, Knowledge, Govern), Assign work, search and commands, the watchlist, Stop all work, Settings.
- Design tokens (`ux.md` §6): the Windows system font, colour roles (spruce for actions, amber only for authority, red only for stops), light and dark following Windows; Lucide icons with their `dependencies.md` row and `npm audit`.
- The four voices (`ux.md` §2.2) and the row, card, page and peek forms every object uses.
- The T3.6 screens move into the new structure without losing a function or a test; Q8 and Q12 stay green; keyboard use and reduced motion as before.

Done when: the shell and components are in place, every T3.6 test passes in the new structure, and Silviu has tried it.

**Status (8 Nov 2026).** Done. `apps/desktop/src`: `ui.tsx` (the four voices: `DelegoCard`, `ModelText`, `Untrusted`; `Pill`, `Planned`, `Facts`, `Meter`, `PageHead`, `Glyph`), `Shell.tsx` (the rail of `ux.md` §3 with Operate, Build, Knowledge, Govern; search and commands on Ctrl K; Stop all work, which asks first and cancels each live run through `run.cancel`; Settings; the engine line), `Later.tsx` (the places later tasks build, each saying what it will hold and which task builds it, with no invented data), `App.css` (tokens: the Windows system font, spruce for actions, amber only for authority, red only for stops, light and dark following Windows; reduced motion). The T3.6 screens moved without losing a function: Home is the Control room (needs you, work in progress, recently finished, latest outputs, engine), a run is the task page (state, steps with what each may do, approvals as Delego cards, the report labelled "written by the model" with its citations, the code check with what it proves and does not, the timeline, what the run was given, limits used, cancel), Approvals is Permissions → Waiting for your answer. Assign work stays disabled until T3.6b. Words are "clear, still technical" (`ux.md` §2.11): the clear term with Core's term beside it. The window opens at 1280×820, centred, minimum 900×600 (options checked in the installed CLI's `config.schema.json`). New dependency: `lucide-react` 1.61.0 (`dependencies.md`), `npm audit` clean. Tests: Q12 and Q8 pass unchanged in the real window (the lines and buttons they read are kept exactly), the UI suite three runs in a row, `check-all`. Silviu tried it on the live W1 run (8 Nov 2026) and asked for two things: clearer technical words (done here) and talking to agents (planned in `ux.md` §4.3a and T3.6b).

## T3.6b — Control room, Work and the task page

- Control room, Work board, Assign work and the task page (`ux.md` §4.1–4.3) on real Core data; agents are app presets in M3 (`ux.md` §4.4).
- Protocol, each with its schema, Core handler, shell command entry and Q8 test: a brief check that evaluates a task without starting it (the data rules, may / asks / never, acceptance criteria and limits come from Core, never from the WebView); `RunSummary` with phase and last activity; a link between tasks for follow-ups; watchlist storage.
- Stop all work uses `run.cancel` for each live run; nothing new in Core.
- Talking to agents (`ux.md` §4.3a, Silviu 8 Nov 2026): a Conversation beside every task and Talk to {agent} on the agent page; a message that asks for work becomes a brief Core checks, linked to the conversation; a question about the work becomes a follow-up task with the same inputs; the person answers an agent's question through a new `run.answer` command over Core's existing `provide_input` (runs that may ask carry `ask_user` in their pinned configuration), with Q8 and e2e tests using a scripted model that asks. Notes to a working agent are not in this task (runtime change, decided later).

Done when: each screen works from real Core data, the new commands are tested like the others, Silviu can talk to an agent (give it work, ask a follow-up, answer its question), and Silviu has tried it.

**Status (9 Nov 2026).** Done. The release build was opened for Silviu on the trial data (`target/live-data`), and he approved the task for commit the same day. Core and protocol: `task.brief` (`apps/engine/src/brief.rs`: the task resolved by the same function as `task.submit`, then the data policy's localities, where the model calls' context may go as the worker decides it, and the policy decision for each tool of the envelope, untainted and tainted; nothing created, recorded or called); `run.answer` over `ledger::provide_input`, which now also refuses an answer to a question the run is not waiting on; follow-ups (`task_links`, migration 0009; `follows` on `task.submit` and `task.brief`, `follows` and `follow_ups` on a run's state, the link in `run.created`); `RunSummary` with phase, last event and its time (a worker taking or releasing a run left out), model and tool operations so far, pinned limits, skill and the run it follows; the watchlist (`watchlists`, migration 0010; `watchlist.get`, `watchlist.set`; a display preference, not an event); `ask_user` in a run's pinned view. `ctl task brief`, `run answer`, `watchlist show|set`. The shell lists `task_brief`, `run_answer`, `watchlist_get`, `watchlist_set` with their argument rules; the capability grants exactly them. Desktop: the Control room (needs you, now with agents' questions answered in place; agents; work in progress with each run's agent, steps and last activity), Work (the board by status, a filter per agent, search), Assign work (agent preset, objective with starting points, model from those enabled in Core, data class, may ask me, limits, then the brief Core composed: Change, Discard, Start), the task page with the Conversation (your request, the agent's words labelled as written by the model, its questions with an answer box, your answers, how it ended; after the run a message becomes a follow-up through its brief), Agents and the agent page (now, what it may do as Core derives it, its work, configuration, record, Talk to {agent}), and the watchlist in the rail with live state. Agents are app presets (`presets.ts`); the model is chosen per task, no model name in the app. Tests: ledger (answer to another question refused, follow-up links only within a workspace, run list activity, watchlist), protocol round trips and schemas, shell argument rules, Q8 cases for the four commands, e2e through `ctl` (answer, brief, follow-up, watchlist across a restart; a brief with a provider model, including refusals by the data rules), and a real-window test (`t36b_an_agents_question_is_answered_in_the_real_window`). Tried in a development window on test data: answering a question, a follow-up's brief, the board, Assign work, the agent page, pinning.

Found while testing: with the new window test beside them, Q8 sometimes failed under load. A window that opens or closes takes the foreground; a click posted to a button of a native confirmation that is not active can be lost (documented for `BM_CLICK`), so Q8's Cancel was lost and its confirmation stayed open; in some runs typing done on the same computer then reached it, and Tab then Enter approved it (one recorded answer even held the typed words). The app decided correctly every time; the tests interfered with each other. Silviu's decision (9 Nov 2026): the window tests run one at a time (a lock in `tests/integration`), and the new test fills its field without taking the focus; then 8 runs in a row under load passed. The dialog itself, which stray keys can approve, is `ideas.md` I-9, decided for M4's native confirmation task.

## T3.7 — Models, Skills, Documents and Reports screens

- In the structure of `ux.md`: Agents → Skills, Connections → Models and Tools (a read-only tool catalogue with each tool's effect, origin, review and usage, `ux.md` §5), Library, and the agent page's Tools tab.
- Models: providers, models, locality, each capability's qualification level, a qualification paused by a quota and how to continue it, the data policy per class.
- Skills: list, import from a folder the user picks in a native dialog of the shell (never a path typed in the WebView), enable.
- Documents and reports: add documents through the shell's native file dialog, with a data class; reports shown with HTML disabled.
- The file and folder dialogs are the Common Item Dialog, through the `windows` crate in `delego-win` (T3.0).

Done when: every M2 `ctl` step Silviu used has its screen, tested against a real Core, and Silviu has tried them.

**Status (9 Nov 2026).** Done. The release build was opened for Silviu on the trial data (`target/live-data`), and he approved the task for commit the same day. Core and protocol: `provider.list` gives each model its latest qualification per capability (level, passed, runs, identity; `null` before any) and a paused full qualification (calls done of planned, started, continue until), read without discarding anything; `skill.list` gives a validated package's description, requested tools, required capabilities and limits; `document.list` (each document once at its latest version, by file name only) and `tool.list` (the read-only catalogue: operation, class, egress, idempotence, origin, argument schema, requesting skills, and use from the record: calls, allowed, asked, refused; `apps/engine/src/catalogue.rs`). `ctl document list`, `ctl tool list`. Native dialog: `delego_win::files::choose`, the Common Item Dialog through the `windows` crate (0.62.2, already in the graph; features recorded in `dependencies.md`; signatures read from its source), only with the `dialogs` feature. Shell: `document_list`, `tool_list`, and `document_choose`, `skill_choose`, which take no path: the shell checks the arguments, shows the dialog (one at a time, on the main thread, modal to the window) and sends Core only the person's choice; Core's path-taking commands stay off the surface (the Q8 gate test that forbids `document_add` and `skill_import` is unchanged). Desktop: Connections → Models (where each class may go, editable; each provider with its address, format, locality and key name, enable or disable; its models with each capability's level, a paused qualification and Continue, a pause between calls for providers with a per-minute limit, Test with one call, Qualify, Enable; the models a provider offers; Add a provider, whose key is still stored by the script until T3.8), Connections → Tools (the catalogue), Tool servers and Accounts (planned M5, M4); Agents → Skills (each package's review, Import from a folder, Enable), Agent Studio (planned M5), the agent page's Tools tab; Library → Reports (version, producing task and agent, the reader with citations), Documents (add with a class, list), Memory (planned M5). Tests: the paused and completed qualification in `provider list`, the catalogue's use counts after an approved and a refused call, the document list (no path) and skill details, the shell's rules, Q8 cases for the four commands plus `q08_a_document_or_skill_comes_only_from_the_shells_own_dialog`, and a real-window test that adds a document through the real Windows dialog and cancels one (`t37_a_document_is_added_from_the_windows_file_dialog`). Tried in a development window on a copy of the trial data: Models with the paused Gemini qualification, Tools, Skills, and adding a document through the dialog.

## T3.8 — Entering a key without the WebView

- A native dialog of the shell takes a provider's key and stores it in Credential Manager (`delego/provider/<name>`), checks only its shape (length, expected prefix when the provider documents one) and never shows it; the WebView only asks for the dialog to open.
- The dialog is the Windows credential prompt (`CredUIPromptForWindowsCredentialsW`, generic credentials); its output buffer is cleared and freed as Microsoft documents (T3.0).
- `security.md` §6 (client side, rule 2) still says credential entry goes to Core; it changes with this task: the key goes from the prompt to Credential Manager inside the shell and never crosses the pipe.

Done when: a test shows the key never crosses the WebView or the pipe, and a wrong-shaped value is reported before anything is stored.

## T3.9 — W1 from the UI

- From the UI only: add the documents, choose the skill and the model, submit, follow the run, read the report with its citations, see the `run check` result.

Done when: W1 succeeds end to end from the UI on a qualified live model, checked by `run check`.

## T3.10 — Gate tests and review walkthrough

- Q8 and Q12 named after their ids; the process-level suites looped 20 times; `docs/review/M3-command-center.md`: a plain-language walkthrough of the command surface, the native confirmation and the event replay, linked to code and tests, as for M1 and M2.

Done when: the gates pass on Windows CI and the walkthrough is written.

---

## M3 exit gate

- [ ] Q8 and Q12 pass on Windows CI
- [ ] W1 succeeds end to end from the UI
- [ ] The UI process suite passes 20 consecutive local runs
- [ ] The WebView has no filesystem, shell, HTTP or opener permission (capability file and test)
- [ ] `docs/review/M3-command-center.md` written, and Silviu confirms he can follow it
- [ ] The M2 item left open is closed

Then the M4 task list is written, using what M3 taught us.
