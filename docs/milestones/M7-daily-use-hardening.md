# M7 — Daily-use hardening

Status: **gate passed on 11 Dec 2026** (Windows CI run 48836232362 and the clean-machine run 48836608958 on fc52fae, and Silviu's confirmation of the walkthrough); M8 is next. The task list was written on 7 Dec 2026 (T7.0), the day M6's gate passed (Windows CI run 47703582321 and Silviu's confirmation of the walkthrough).

## Goal

Delego can be used every day, on Silviu's own computer, without a developer standing by. It is installed from a package, updated from a package, and its data survives a broken disk, a new computer and an update while work is in progress. Old run content goes away on a schedule. When something waits for the person, Windows says so. When something goes wrong, the person can see what and save it for whoever helps.

The objective is `architecture.md` §21's:
- installer;
- signing;
- backup and restore;
- migrations;
- updates (ADR-030);
- retention;
- diagnostics;
- run bundle export;
- bounded relationship view.

To these, Silviu added Windows notifications and a tray icon (T7.0), and W4 live left six small things in the window (M6 T6.9).

Authority does not change. The policy, approvals, grants, data classes, localities and the native confirmations of ADR-012 stay exactly as M6 left them. M7 adds no tool and no connector, and no new way for anything to leave the computer.

## Built on M6 and earlier

- **Startup reconciliation** of the content store (T2.12): staging files and orphans are removed, missing or changed bytes are reported. A restore leans on it.
- **The migration runner** (`delego-storage`, `migrations::migrate`):
  - one transaction;
  - the foreign keys checked before the commit;
  - a database newer than the build refused (`StorageError::NewerSchema`);
  - a recorded history that names another file refused.
- **The event chain** (T1.2, `architecture.md` §15.1) covers each payload's hash, not the payload. Payloads (`payloads`, migration 0002) were built to expire, and `events verify` still passes after they do.
- **Opaque provider state** is sealed with DPAPI before it is stored (`delego_models::StateSealer`, `DpapiSealer`, `delego-runtime`'s conversation receipts).
- **An operation that waits for its account** (ADR-033, M5 T5.1).
- **The native confirmations** (ADR-012) and the Windows open and save dialogs in `delego-win` (T3.7, T5.6).
- **The shell** starts the `delego-engine.exe` beside it (`apps/desktop/src-tauri/src/lib.rs`).
- **The release desktop** is built with `npm run tauri build -- --no-bundle`; no installer is made yet. The workspace version is still `0.0.0`.
- **Logs** go to `<data dir>\logs` (`--log-dir`). Nothing deletes them yet.
- **ring 0.17.14** is already in the dependency graph, as rustls's crypto provider (`docs/dependencies.md`).

## Words

- **Package.** What installs or updates Delego: the installer, plus a manifest that names the product, its version and the installer's SHA-256, signed with Delego's key.
- **Backup.** A consistent set: the database at one instant, the sources, artifacts and skill packages it refers to, and a manifest with the hash of every file and the head of every event stream.
- **Run bundle.** One run's proof, exported: its events, context manifests, receipts, the artifacts it produced, their hashes and the chain head (`architecture.md` §15.1).
- **Payload.** A run's content: model messages, tool results, the passages it read, sealed opaque state. Retention deletes payloads. Their hashes stay in the chain.
- **Tombstone.** The row that says a payload was deleted, when and under which rule. It keeps the payload's hash.

## How to work in M7

As in M6:
- **Tests first** for every invariant.
- **One task at a time**, each commit naming its task.
- **`bash ci/check-all.sh`** before every commit. The commit goes ahead only on its `exit 0`.
- **Independent review.** Each change to `delego-policy`, the `delego-tools` dispatcher, `delego-ledger` and `delego-win` is reviewed by an independent agent, following `docs/review/security-review.md`. The same goes for the package check (T7.7, T7.8), since it decides what code is installed. M7 should need no change in `delego-policy`. If one seems needed, stop and ask.
- **Silviu's data.** Silviu's real data folder (`%LOCALAPPDATA%\Delego`) is never opened, backed up, restored or migrated by a test or a walkthrough. Every trial uses a test data folder.
- **Nothing installed on Silviu's computer** without his yes at that moment.
- **CI.** The clean-machine workflow (T7.14) runs by hand, only for the gate, inside the month's budget (`AGENTS.md`).
- **No live model runs** are planned. If one is needed, it uses DeepSeek's credit and synthetic documents.

---

## T7.0 — Decisions

- ADR-030, the update mechanism.
- How packages are signed, with no new expense.
- Where the clean Windows machine of the gate comes from.
- Notifications and a tray icon: in M7 or later (`ux.md` §9).
- How long run content is kept.
- How backups are made and kept.

Done when: the decisions are recorded and this task list is written in full.

**Status (7 Dec 2026).** Done. Silviu decided, each as recommended:
- **Updates come from a file** (ADR-030, accepted).
  - The package of a new version is built by the developer and handed to Delego as a file.
  - Core checks its signature with Delego's key and makes a backup. The person confirms the install in the native confirmation.
  - The installer then runs, and runs and approvals continue after it.
  - Delego needs no network for this, and the shell keeps none.
  - Looking for updates on the internet waits for a public place to publish them, which needs a public release (ADR-025) first.
- **Delego's own key signs packages, at no cost.**
  - The key is an Ed25519 key, kept in Windows Credential Manager. No one sees it.
  - It signs each package's manifest. Delego refuses a package that is unsigned, signed with another key, changed, or older than the running version.
  - Microsoft's Authenticode signature (a paid certificate or Azure Artifact Signing) waits until before a public release. Until then, Windows warns about an unknown publisher on the first install.
- **The clean machine is GitHub's Windows runner, at the gate only.**
  - It is a separate workflow, run by hand (T7.14). One job installs version N, makes runs and an approval, backs up and updates. Another job, on a fresh runner, restores and verifies a run bundle.
  - The manual part is done on Silviu's computer, through computer use, in a test data folder (T7.15).
- **Notifications and a tray icon are in M7** (T7.12).
  - A Windows notification goes out for what waits for the person: an approval, a question, a plan step.
  - In Settings, the person chooses pop up, quietly or off.
  - They come from the shell's Rust side. The WebView gets no new permission.
- **Run content is kept 90 days after the run ends** (T7.9).
  - Then its payloads are deleted. Its artifacts, its summary and its event chain stay, so it still verifies.
  - The period can be changed in Settings. A run bundle exported before keeps everything.
- **Backups are automatic and not encrypted** (T7.3).
  - One is made every day and before every update, in the data folder, and the last 7 are kept. "Back up to…" writes one to a folder the person chooses.
  - They are not encrypted, like the database itself. The window says that a copy outside the data folder holds the documents in clear.
  - No key or token is ever in a backup.

## T7.1 — Dependencies at the milestone's start

The update policy (`docs/dependencies.md`): patch releases monthly, minor releases at each milestone, security advisories at once.
- **Rust.** Minor updates within each pinned requirement, each with its row in `docs/dependencies.md`, and `cargo deny check` and `cargo audit` passing.
- **jiff 1.0** (15 Nov 2026) is reviewed now, as its row says. The move is made only if its API for what T5.9 uses (zone by name, local time to instant with `compatible()`, instant to local time) is unchanged in meaning, read in its source and changelog; otherwise it is recorded why not.
- **chrono's RUSTSEC-2026-0543** (unmaintained) is checked again.
- **npm.** Minor updates of the desktop's locked packages, at least two weeks old, with `npm audit --audit-level=moderate`.
- **Tests.** The full `ci/check-all.sh` and one Windows CI run on `main` after the update.

Done when: check-all and Windows CI pass on the updated lock files.

**Status (7 Dec 2026).** Done; Windows CI runs on its push to `main`. Every release taken is at least two weeks old (published by 23 Nov 2026), except one taken for a soundness bug. The details are in `docs/dependencies.md` ("M7's milestone update").
- **Rust.**
  - 76 new versions in Cargo.lock, each chosen with `--precise` where cargo would take a newer one.
  - tauri 2.12.7 and tauri-build 2.7.6, bug fixes only.
  - pin-project-lite 0.2.19, newer than two weeks: every earlier release was yanked for a soundness bug in its macro. Its diff was read: macro rules and tests only.
- **jiff 1.0.2.**
  - Its source and changelog were read against 0.2.40. Only the `Zoned` rename touches Delego: one call in `schedule::local_text`.
  - `TimeZone::get`, `to_ambiguous_timestamp` and `compatible()` have the same code, so gaps and folds resolve as at T5.0.
  - The IANA database moves to 2026f.
- **chrono's RUSTSEC-2026-0543** is still needed through rmcp 3.9.0. rmcp 3.12.0 (26 Nov 2026) makes chrono optional, but it is newer than two weeks. The move to it, which ends the exception, is reviewed as its own dependency change from 10 Dec 2026.
- **npm.**
  - @tauri-apps/api 2.12.5, @tauri-apps/cli 2.12.6, lucide-react 1.78.0, vite 8.3.8, @vitejs/plugin-react 6.3.0, vitest 5.1.1, jsdom 31.0.1.
  - TypeScript stays on 6.x.
  - `npm audit` finds nothing.

## T7.2 — What W4 live left in the window

Six small things found in W4 live (M6 T6.9). None is about authority.

1. **The account by its name; the artifacts by their paths.**
   - Today the approval card and the native confirmation name the account by its id. The native confirmation also shows "Artifacts: 1" and the action's digest.
   - After: both name the account by the name the person gave it. Each artifact appears as its path, version and short SHA-256. The digest stays, below them.
   - The words shown are still built from the approval's exact subject, so the person approves what is shown and nothing else (ADR-012).
   - The native confirmation is `delego-win`'s, so this change is reviewed independently.
2. **Numbers in the plan's native confirmation.**
   - Today it writes "1 rework rounds" and "5000000 tokens".
   - After: singular and plural, and grouped digits ("5,000,000 tokens").
3. **A plan step's run in the Control room.**
   - Today a run whose step failed its check by code is listed as Done (the Courier's run after the denied publication).
   - After: the run's row says that its step's check failed, from the plan run's record.
4. **A plan run past its deadline.**
   - Today a plan run waiting for the person stays WAITING past its deadline, and the window says so nowhere.
   - After: the plan's page and the Control room say that the deadline passed and when. No step starts after it, as today (ADR-034's limits).
5. **Changing a plan from the window.**
   - Today only `ctl plan update` can make a new version.
   - After: Workflows gains "Change this plan". It opens the current version in the plan editor of T6.5 and saves a new draft version, checked when written, as `plan update` is. Running it still needs the native confirmation.
6. **An Investigator called `inbox.read` with a document's name** (its first two attempts in W4 live).
   - After: the tool's description (T5.18) and its refusal text say that it takes an inbox file's id from `inbox.list`, and name the tool that reads a document.
   - An eval case of the skill that met it covers it.

**Tests first:**
- the fast frontend tests (Vitest) for 2, 3, 4 and 5;
- the native confirmation's text for 1 and 2, in the shell's tests;
- the window test (`ci/ui-suite.sh`) for 5;
- a builtin-tool test for 6.

Done when: the tests pass and the UI suite passes 20 consecutive runs.

**Status (7 Dec 2026).** Done. Each item as asked, with two corrections to item 6's wording:
1. **The account by its name; the artifacts by their paths.**
   - Core's `approval.pending` view adds `connection_name`: the account's or tool server's name, read by the subject's exact `connection` id, and whether it is removed. Accounts and tool servers keep their rows when removed, and their names are unique only among active ones, so a removed one is marked "(removed)".
   - The name is a label: the subject, the digest, the dispatcher and the pinned configuration are unchanged. With no name, the id is shown, as before. That includes a store that cannot read the name now: the approval queue stays readable, as the thirteenth independent review requires. `check-all` found this when the tool servers' table was unreadable.
   - The native confirmation shows "Account: <name>" or "Tool server: <name>", then one line per artifact ("Artifact: "<path>", version N, SHA-256 <16 hex>…"), every one the digest binds, then the digest.
   - The approval card says "On which account" or "On which tool server" with the same name.
2. **Numbers in the plan's native confirmation.** "40 model calls, 800,000 tokens, 1 rework round, 60 minutes": singular for one, digits grouped by commas, as the text is English. A fan-out of one item says "its 1 item". The plan's card in Workflows says "1 token" and "tokens" the same way.
3. **A plan step's run in the Control room.** A task whose plan step failed its check by code says "Its plan step failed" on its row, with "Step <key>[, item N,] of the plan "<name>" failed: <reason>" from the plan run's record. The plan is named as its Workflows card names it. Only the step's latest run is marked, so an earlier run that was sent back is not.
4. **A plan run past its deadline.** Its card says "Its deadline passed at <time>: no step of it starts again. Stop it to end it." and offers no "Try … again", since Core refuses a retry after the deadline. In the Control room, a plan run that waits for the person, or is past its deadline, is a card in Needs you ("A plan waits for you", "Open Workflows"), counted with the rest.
5. **Changing a plan from the window.**
   - "Change this plan…" on a plan's card opens its latest version in the T6.5 form, as it is. "Save as a new version (a draft)" sends `plan_update`, which Core checks as `ctl plan update`. It answers "Saved as version N, a draft: approve a run of it to start it.", and the new version runs only after the native confirmation.
   - The form never changes what it does not show. Each step keeps its config and acceptance while its agent is unchanged. The version's model is kept, even one not enabled now (offered as "as this version has it (not enabled now)"), never replaced by the first model listed.
   - A version the form cannot hold as it is, is not opened. The card says why: a step owns more than one output, waits for a later step, takes an input that is not another step's output, or the steps use different models. `ctl plan update` changes those.
   - A version an agent proposed (M6 T6.7) says so in the form. What the person leaves word for word stays the proposer's words (the review's finding 2, below).
6. **`inbox.read` called with a document's name.** Two corrections to the wording above:
   - There is no `inbox.list`: `inbox.read` takes a file's name, and the inbox's files are named in the task (T3.9) or a routine's firing (T5.10).
   - A tool's description names no other tool (T5.18), because a run is offered only some tools. So its description and its "not found" refusal say, in words, that it reads only files the person added to the inbox, that a document already in the workspace is not one of them, and to search the workspace for it and read it by its source id.
   - The tool's schema is unchanged, so its version and digest are too.
   - The evidence-report skill's eval gains `names-a-document-not-an-inbox-file`: the model tries `inbox.read` with a workspace document's name, is refused, searches and writes its report. The skill is now version 1.1.1, as its package changed.

**Tests.**
- The shell's tests (`delego-client`, 44): the account named and each artifact by its path, the singular and plural with grouped digits, the plan's limits and a one-item fan-out.
- Core: `w2` and `toolservers` check `connection_name` for an account and a tool server.
- `builtin`: `inbox_read_says_a_workspace_document_is_not_an_inbox_file` (the words, and no other tool named).
- `skill_evals`: the new case.
- Vitest (59 with the reviews' cases): `approvals.test.tsx`, `home.test.tsx` and new cases in `plans.test.tsx` (limits in words, a run past its deadline, a task that is a plan's step, changing a plan).
- Window test `t72_a_plan_is_changed_in_the_window_into_its_next_version`: a plan written in Workflows is changed into version 2, and through `ctl` version 1 is unchanged, version 2 has the new task and limits and everything else of version 1, and nothing runs.

**Independent review (7 Dec 2026).**
- **Scope.** A reviewer agent, without the author's context, reviewed the change by `docs/review/security-review.md`.
- **Verdict.** The native confirmation still shows only Core's record of the exact action the digest binds. The name is a faithful label for the bound id, every bound artifact is listed, and nothing new lets the WebView decide an approval or start a plan.
- **Findings.** Each was verified and fixed with a test:
  1. **Important: a model's plan name in the Control room.** The Control room named a plan by its latest version's name. A coordinator's model may have written that name, and it was shown inside Delego's own card ("A plan waits for you") and on a task's row.
     - Fix: Home names a plan as Workflows does (`planCardName`, read with the plan's versions): the newest version that is not a coordinator's, and a version the Planner proposed in Delego's words.
     - Vitest: `a plan's name outside Workflows`.
  2. **Important, Silviu's decision: "Change this plan" made a proposal the person's.** It turned a version the Planner proposed into the person's own, even saved unchanged. Its name and tasks were then shown, and recorded in each step run's manifest, as the person's. That contradicted Q24 (`security.md` §14). Silviu chose to keep the provenance.
     - Core now says, from its records of the plan's versions, whose words a version's name, each step's task and its fan-out items are (`words_of`: `name_by`, `goal_by`, `items_by`). In a version an agent proposed, they are its proposer's. In the person's version, a text is the words of whoever first wrote it word for word in that plan: the agent's when the earliest version that has it is a proposal; the person's when they wrote it first (a later proposal that copies it changes nothing) or rewrote it.
     - These words are shown as the model's in the Workflows card ("Version N is yours, changed from a proposed version. Kept word for word, so a model's words: …", in the untrusted voice), the plan's name ("A plan the Planner proposed, changed by you"), the form's warning, the native confirmation (title "Run version N of a plan changed from a version the Planner proposed?", "(its name, written by the Planner)" and a "Kept word for word…" line), the work board, and the step run's `goal_by`, which its manifest reads.
     - No change in the ledger: the view, the board and the pin read the versions Core already keeps.
     - Tests:
       - `a_name_or_task_is_the_words_of_whoever_first_wrote_it_in_the_plan` (engine unit);
       - `a_proposed_plan_saved_by_the_person_keeps_whose_words_are_whose` (`proposals`: saved as it was, then with its name and one task rewritten, through `ctl plan update`; the view, the board and the pin);
       - `running_a_plan_the_person_saved_from_a_proposal_says_which_words_are_a_models` (shell);
       - Vitest `a version the person saved from a proposal`.
  3. **Minor: "(removed since this was asked)" could be untrue.** An account can be removed before an approval is asked for. It now says "(removed)".
  4. **Minor: no Core test of the name's lookup.** Added `an_approval_names_the_account_its_exact_id_had`: an account removed and its name given to a new one, an unknown id, no account.
  5. **Minor: a path could imitate a line of the confirmation.** An artifact's path, chosen by a model, could push a fake "Digest" line onto a wrapped line with spaces and invisible characters. Now:
     - the path is quoted;
     - `shown` drops every format character (Unicode Cf);
     - any run of spaces or line breaks becomes one space.
     - Test: `a_path_cannot_imitate_a_line_of_the_confirmation`. `untrusted_text_cannot_disguise_the_destination_or_flood_the_window` now expects one space where a line break and a carriage return were two.
  6. **Minor: the form's title named a version number Core may not give.** It now says "Change this plan: a new version from version N". Core's answer gives the number.

**Second independent review (7 Dec 2026).**
- **Scope.** A second reviewer agent, without the author's context, reviewed the first review's fixes and the change as it then stood, by `docs/review/security-review.md`.
- **Findings.** Each was verified and fixed with a test:
  1. **Important: the form's trimming lost the provenance.** The window's form trims a name, a task and an item before it saves them (JavaScript's `trim` also drops U+FEFF), and a text box gives its own line breaks. Core compared texts exactly, so a proposal saved unchanged could become the person's words.
     - Fix: Core compares the words as a person reads them (`delego_protocol::text::words`, new: invisible characters left out, blank space of any kind and length as one space, none at the ends). The module is in `delego-protocol`, which Core and the shell both use: `architecture.md` §6 does not let the shell's client depend on `delego-domain` (`check-all`'s Q7 test said so when it was first put there). A text with an invisible character is also compared exactly, so invisible characters a model added to the person's words (some reorder what follows) stay the model's.
     - Test: `a_name_or_task_is_the_words_of_whoever_first_wrote_it_in_the_plan` gains a trimmed name, a task with U+FEFF and a line break, a CRLF, an item with spaces, one word changed, a task moved to another step, and the person's task copied by a coordinator with U+202E.
  2. **Important: a model's name on a plan run's card.** The run's card, its Stop button's label and a version's steps' list were named by the version's name, which a model may have written.
     - Fix: the window names a version only by `versionName`: the person's own name, or "A plan the Planner proposed", "A plan step check's model proposed", "A plan the Planner proposed, changed by you". A run whose version is not read yet is "a plan".
     - Vitest: `a run of a version whose name a model wrote`; the proposed versions' steps' lists.
  3. **Minor: a plan with only a coordinator's versions in view.** The Workflows card fell back to the summary's name, the latest version's.
     - Fix: Core's `plan.get` always gives the person's newest version, however many changes a coordinator proposed after it (`shown_versions`); the window names a coordinator's version in Delego's words, and a plan whose versions are not read yet "A plan".
     - Tests: `a_plans_answer_keeps_the_version_the_person_may_run`; Vitest `is Delego's words when only a coordinator's version is read`.
  4. **Minor: blank glyphs and default-ignorable characters in the confirmation.** The blank Braille pattern (U+2800) shows as space and Hangul fillers, variation selectors, the combining grapheme joiner and tag characters show nothing, but `shown` kept them.
     - Fix: `shown` drops every character `delego_protocol::text::is_invisible` names (Unicode 16.0's format characters and default-ignorable code points) and treats `is_blank` ones as space.
  5. **Minor: one space hid how much blank space a value had.** `shown` now counts a run of two or more ("‹150 spaces›"; its form since the third review, below); a tool's description, a routine's task and a memory's statement keep one space.
     - Tests: `a_path_cannot_imitate_a_line_of_the_confirmation`, `untrusted_text_cannot_disguise_the_destination_or_flood_the_window`.
  6. **Minor, performance.** `words_of` read every earlier version for every text, and `plan.get` built a view of every version. Core now reads a plan's first writers once (`Writers`) and builds only the views it gives (`within` takes any iterator).
  7. **Tests.** Added: the run card with a proposed or kept name, the Control room's wiring (`a plan in the Control room`, with a mocked `plan_get`), and a task moved to another step. A redundant assertion (versions after the one read) was dropped: the earliest version with a text is never after the one that has it.

**Third independent review (7 Dec 2026).**
- **Scope.** A third reviewer agent, without the author's context, reviewed the fixes for the second review's findings, by `docs/review/security-review.md`. It verified fixes 2 to 6 as correct, and that `plan.get` stays far below a frame with the added version.
- **Findings.** Each was verified and fixed with a test:
  1. **Important: a model's invisible characters became the person's after the form's trim.** A coordinator could append tag characters (words a model reads, which show nothing), then a line break, to the person's task. Once the person adopted it, a later save from the window's form trimmed the line break; the words were the person's and the exact text was in no earlier version, so the task became the person's.
     - Fix: a text with an invisible character is compared with its invisible characters where they are, and its blank space as a form gives it back (`delego_protocol::text::spaced`: blank space as one space, none at the ends, U+FEFF as blank space). So the coordinator's characters stay its own through a trim; a different invisible character is a different text.
     - Tests: `a_name_or_task_is_the_words_of_whoever_first_wrote_it_in_the_plan` (tags with a line break and U+FEFF, adopted, then trimmed: still the coordinator's; the person's own invisible character replaced by a coordinator's: the coordinator's) and `a_text_spaced_as_a_form_gives_it_back_keeps_its_invisible_characters`.
  2. **Minor: one more place named a version by its model's name.** Saving a planning agent's proposal from its run said "Saved as a draft: <its name>…" (since M6 T6.7). It now says "Saved as a draft: A plan the Planner proposed, version N…" (`proposalSavedWords`). Vitest: `says a proposal was saved in Delego's words`.
  3. **Nit: the count could wrap and be cut in two.** The count had a space inside, so the dialog could wrap in it, and the cut at 600 characters could fall inside it. Its brackets (U+27E8, U+27E9) are not in Segoe UI, the dialog's font. It is now "‹150 spaces›": single guillemets, which Segoe UI has, and a no-break space; the cut comes before a count that does not fit, whole. The docs no longer say that a single space cannot wrap or that blank space at a value's ends is counted. Test: `untrusted_text_cannot_disguise_the_destination_or_flood_the_window`.
  4. **Nit: the prepended concatenation marks show.** U+0600-0605, U+06DD, U+070F, U+0890-0891, U+08E2, U+110BD and U+110CD are format characters that show as a sign over the digits after them; `is_invisible` no longer names them, so the confirmation keeps them. Test: `invisible_characters_are_the_format_and_default_ignorable_ones`.

**Checks.** `ci/check-all.sh`: every check passed. `ci/ui-suite.sh 20`: 20 consecutive runs passed, each with all 20 window tests, `t72_a_plan_is_changed_in_the_window_into_its_next_version` among them. The three reviews changed no crate the security rules name as critical (`delego-policy`, the dispatcher, `delego-ledger`, `delego-win`); the third review's fixes were not reviewed again.

## T7.3 — Backups

- **What a backup holds** (`architecture.md` §11.4):
  - the database at one instant, copied inside one read transaction, either by SQLite's online backup or by `VACUUM INTO`, whichever `rusqlite` supports as documented with the features already enabled; if a new feature is needed, its row is updated first;
  - the sources, artifacts and skill packages that copy refers to;
  - a manifest with each file's SHA-256 and size, the schema version, Delego's version, when it was made, and the head of every event stream.
- **What it never holds:** a key, a token or anything else in Credential Manager. Opaque provider state stays sealed, as it is in the database, and cannot be opened on another computer (T7.4).
- **Made while work goes on.**
  - Content files never change once written, so they are copied after the database.
  - A backup holds a lock that stops retention (T7.9) and startup reconciliation from deleting a file it still has to copy.
  - A backup that fails leaves no folder that looks complete: it is written under a temporary name and renamed when its manifest is written last.
- **When.**
  - Every day, when Core runs and the newest automatic backup is more than 24 hours old.
  - Before an update (T7.8) and before a migration (T7.5).
  - On the person's request.
- **Kept.** Automatic backups go in `<data dir>\backups`, and the last 7 are kept. Those made before an update or a migration are kept apart, the last 3.
- **"Back up to…"** writes one to a folder the person chooses, through a Windows folder dialog. If the dialog needs new code in `delego-win`, that code is reviewed independently. The window says that a backup outside the data folder holds the documents in clear.
- **`ctl`:** `backup now [--to <folder>]`, `backup list`, `backup verify <folder>`.
- **Settings → Engine** shows the backups: when, where, size, and whether each verifies.
- **Tests first** (`apps/engine/tests/backup.rs`, the gate's part `q15_*`):
  - a backup made with a run in its model call and an approval pending holds both, and its manifest verifies;
  - a changed, missing or added file in a backup is reported by `backup verify`;
  - a backup holds no secret: the test stores a known test credential and searches every byte of the backup for it;
  - retention and reconciliation do not delete a file a running backup still copies;
  - a backup cut off before its manifest leaves no complete-looking folder;
  - only 7 automatic backups and 3 update or migration backups are kept.

Done when: the tests pass, `architecture.md` §11.4 says what was built, and the recovery suite passes 20 consecutive runs with a backup made during it.

**Status (7 Dec 2026).** Done, as `architecture.md` §11.4 ("As built (M7 T7.3…)") describes. In short:
- **The copy.**
  - The database is copied by SQLite's `VACUUM INTO` (`Database::snapshot_into`), with the features already enabled.
  - Artifacts and sources are copied under their own hashes, each one hashed again as it is copied.
  - Skill packages are rows of the database (`skill_files`), so the copy holds them with no folder of their own.
  - `manifest.json` is written last; the folder keeps its `.partial-` name until then.
- **The lock.** The content store's `content.lock` is held shared while a backup copies and exclusive while start-up reconciliation deletes (`hold_for_copy`, `hold_for_delete`). Retention (T7.9) is to take the same exclusive hold.
- **The record.** Migration 0032 adds the table `backups`: one row per backup, with its last check and, once removed, when.
- **Core.** Core makes and verifies a backup on a blocking thread, one at a time, and the scheduler makes the daily one.
- **The window.** Settings → Engine shows the backups, with "Back up now", "Back up to…" (the folder dialog `delego-win` already had for a skill's folder, so `delego-win` is unchanged) and "Verify". The WebView names a backup only by its id and sees a folder only by its own name.

Choices made where the task left room, each written in §11.4:
- A backup the person asks for in the data folder counts with the daily ones toward the 7 kept, so asking often does not fill the disk.
- When no daily backup exists yet, the first is due 24 hours after the workspace was created.
- A development build reads the backups' time from a clock of its own (`dev-backup-clock`), so a test moves a day ahead without moving routines.
- "Back up to…" refuses a folder inside the data folder: a backup there is the kind "Back up now" makes, and Delego would never remove it.
- A content file that is missing or no longer hashes to its name fails the backup. No backup is made that could not be restored whole.
- The inbox folder is not copied: it holds the person's own files, and what a run read from it is already a source in the copy.
- The kinds `BEFORE_UPDATE` and `BEFORE_MIGRATION` are kept apart (3), but only T7.5 and T7.8 make them.

**Tests.**
- `apps/engine/tests/backup.rs` (gate Q15's part, 6):
  - `q15_a_backup_made_with_a_run_in_its_model_call_and_an_approval_pending_holds_both`;
  - `q15_a_changed_missing_or_added_file_is_reported_by_backup_verify`;
  - `q15_a_backup_holds_no_secret`: a test token stored, used by an approved run, then every byte of a backup in the data folder and of one made with `--to` searched for it;
  - `q15_reconciliation_does_not_delete_a_file_a_running_backup_still_copies`: the backup held in its copy by the new failpoint action `wait`;
  - `q15_a_backup_cut_off_before_its_manifest_leaves_no_complete_looking_folder`;
  - `q15_a_daily_backup_is_made_when_the_newest_is_a_day_old_and_only_seven_are_kept`.
- `backup.rs` unit tests: the 3 made before a change kept apart from the 7, verify finding a change, the paths a manifest may name, a chosen folder inside the data folder refused.
- `delego-storage`: a snapshot taken while a writer goes on; `delego-artifacts`: reconciliation waits for a backup that still copies.
- The recovery suite: `q15_core_killed_during_a_backup_leaves_no_complete_backup_and_the_work_recovers`. Core is killed once at `backup.before_manifest` while a run waits for its approval. After the restart, the approval is unchanged, the run finishes with one effect, and the next backup verifies and removes the partial folder.
- The shell and Q8: `backup_now`, `backup_list` and `backup_verify` take no path, and `backup_choose` takes the folder from the dialog only. Every answer names a backup's folder by its last component.
- Vitest (62): `backups.test.tsx`.

**Review.** No crate the security rules name as critical (`delego-policy`, the dispatcher, `delego-ledger`, `delego-win`) changed, so no independent review was required.

**Checks.** `ci/check-all.sh`: every check passed. `ci/recovery-suite.sh 20`: 20 consecutive runs passed, each with all 29 recovery tests, the q15 backup case among them.

## T7.4 — Restore

- **Into an empty data folder only.** A restore refuses a folder that holds a database, so it never overwrites anything.
  - It runs while no Core holds that folder: Core's pipe is taken before it opens the database (T3.1).
  - It checks the manifest's hashes first and copies nothing from a backup that does not verify.
- **Afterwards Core starts as after a crash:**
  - startup reconciliation;
  - the recovery of runs in flight; an operation whose effect is unknown is reconciled, never retried blindly;
  - every stream's head checked against the manifest's.
- **Where it is offered:**
  - the window's first start, on an empty data folder ("Restore from a backup…");
  - `delego-engine --role restore --data-dir <empty folder> --from <backup>`.
- **Keys must be entered again** (Q15).
  - Providers, accounts and tool servers show which key or token is missing. The window lists them in one place.
  - An operation waits for its account, as today (ADR-033).
  - A model call with no key fails its run today (`delego-models` gateway). Q15 needs the run to wait for its key instead, and that extends ADR-033 to model calls. **This is asked of Silviu first**, as an ADR amendment.
  - **Corrected at T7.4 (8 Dec 2026).** The line above was wrong. Since 6 Nov 2026 a model call with no key, or a refused one, does not fail its run: the run waits with `PROVIDER_UNAVAILABLE`, and the same call is made again once the key is back (`model-gateway.md` §9). What was missing was the restart: after the key was entered in the window, the run waited until `ctl provider enable`. Silviu chose (8 Dec 2026): entering a provider's key starts its waiting runs again, as an account's token does, and the run's page says which key to enter. ADR-033 stays as it is; no operation and no ledger change is involved.
- **Opaque state that cannot be opened** (Q15).
  - DPAPI keys do not travel to another computer. A run whose sealed state cannot be opened continues in a new model segment (`model-gateway.md` §7), with its portable state only.
  - An event records why, and the run's page says so. Nothing is replayed that could not be opened, and the run does not fail for it.
- **Tests first** (`q15_*`):
  - a restore into a folder that holds a database is refused;
  - a backup with one changed byte is refused before anything is copied;
  - after a restore, the pending approval is still pending for its exact digest, and the run in its model call recovers and finishes on the scripted model;
  - with the testkit sealer refusing to open, the run continues in a new segment; the event is recorded, and no opaque state reaches the next request;
  - every stream verifies, and its head matches the manifest's.

Done when: the tests pass and `README.md` says how to restore.

**Status (8 Dec 2026).** Done, as `architecture.md` §11.4 ("Restore, as built (M7 T7.4…)") describes. In short:
- **The restore role** (`apps/engine/src/restore.rs`). It takes the folder's pipe first and refuses a folder that holds a database. It verifies the whole backup before it copies anything. It copies the content files, then the database under a temporary name, and checks the database again: its hash, its schema version, each stream's chain and its head against the manifest's. Only then does it rename it to `delego.db`.
- **The handover.** `restored.json` tells the next Core that the folder was restored. Core records `workspace.restored` once, marks the restored backups as outside this folder (so rotation never removes them), and removes the handover.
- **A new model segment.** The runtime opens a run's sealed provider state when it rebuilds a conversation. State that does not open and was sealed before the latest restore starts a new segment from that call, with portable state only, and records `model.segment_started`. State sealed after the restore still stops the run.
- **Keys.** `credential.list` names every key and token and whether it is stored here. `provider.resume` queues again the runs waiting for one enabled provider. The shell sends it once a key is stored, as it sends `account.resume` for a token.
- **The window.** On a data folder with no workspace, the shell holds its link and starts no Core. Welcome offers "Start a new workspace" and "Restore from a backup…", whose folder comes from the Windows dialog (`Pick::RestoreFolder`). Settings → Keys and tokens and Needs you show what is missing. The run's page says when a run went on in a new segment.
- **`ctl`.** `key list` and `provider resume <id>`. `delego-engine --role restore --data-dir <empty folder> --from <backup folder>`.

Choices made where the task left room, each written in §11.4:
- The restored database is checked again after it is copied, not only the backup before: a copy that went wrong is never put in place.
- A restore cut off before its rename leaves no database. A Core started on that folder removes what was left, and a new restore starts over.
- Which runs start a new segment is decided from Core's record, not guessed from the sealer's error alone: only state sealed at or before the last operation the restored database records (`sealed_before_ms`). A blob that changed later is still a fault and stops the run.
- A development worker seals with a different DPAPI purpose when the data folder holds `dev-sealer`, so a test plays a second computer with real DPAPI (dev-fakes only).
- `credential.list` reads each credential once, with no retry, because the window asks often and Core's thread must not wait.
- A schema version newer than this build knows is refused. An older one is restored and migrated by Core as on any start (T7.5 adds the backup before a migration).

**Tests.**
- `apps/engine/tests/restore.rs` (gate Q15's part, 6):
  - `q15_a_restore_into_a_folder_that_holds_a_database_is_refused`;
  - `q15_a_backup_with_one_changed_byte_is_refused_before_anything_is_copied`;
  - `q15_after_a_restore_the_pending_approval_and_the_run_in_its_model_call_go_on`;
  - `q15_after_a_restore_every_stream_verifies_and_its_head_is_the_manifests`;
  - `q15_a_run_whose_provider_state_does_not_open_after_a_restore_continues_in_a_new_segment`: with the worker sealing as another computer, the run finishes, `model.segment_started` is recorded, and no opaque state reaches the next request;
  - `q15_core_does_not_start_on_a_folder_a_restore_still_copies` (failpoint `restore.copying=wait`).
- `apps/engine/tests/providers.rs`: `q15_a_run_waits_for_its_providers_key_and_goes_on_once_it_is_entered`, `q15_an_account_without_its_token_is_listed_as_missing`.
- `apps/engine/tests/link.rs`: `q15_the_shells_link_restores_a_backup_into_an_empty_folder_then_starts_core`, which also shows that a backup with a changed byte is refused through the shell.
- `crates/delego-runtime/tests/engine.rs`: `q15_provider_state_sealed_before_a_restore_that_does_not_open_starts_a_new_segment`, `provider_state_sealed_after_a_restore_that_does_not_open_stops_the_run`, with the testkit's `MovableSealer` as two computers. `a_changed_sealed_state_stops_the_run_instead_of_losing_it` is unchanged.
- Q8: `q08_a_backup_is_restored_only_into_an_empty_folder_through_the_shells_own_dialog`. `q08_a_key_goes_from_the_windows_prompt_to_the_credential_store_only` now also checks `provider.resume`.
- Vitest: `restore.test.tsx`.
- Changed wording, not weakened: a runtime test that read the authorization header now checks it as the gateway sends it (`Bearer …`).

**Review.** No crate the security rules name as critical (`delego-policy`, the dispatcher, `delego-ledger`, `delego-win`) changed: the restore only calls `delego_ledger::verify_chain` and the existing credential read. So no independent review was required.

**After T7.4: Q20 covers the window (Silviu, 8 Dec 2026).** A vendor name in a T7.4 test was caught in Rust but not in the window's TypeScript, because Q20's scans read only Rust and skills. Silviu chose to extend them before T7.5 (`tests/architecture`).
- The vendor-name and service-name scans now also read the window's source: `apps/desktop/index.html`, and the `.ts`, `.tsx` and `.css` files under `apps/desktop/src/` (`is_window_source`). Its build output and its packages are not read.
- A new check reads the window's `package-lock.json`: no npm package there carries a vendor name (`check_vendor_packages`), the window's counterpart of the crate check.
- The scan found the service name in seven hostile texts of two window tests (`home.test.tsx`, `plans.test.tsx`). They now say "repository token"; what each test checks is unchanged.
- Tests: `q20_rule_detects_vendor_names_in_the_windows_source`, `q20_rule_detects_a_service_name_in_the_windows_source`, `q20_rule_scans_only_the_windows_own_source`, `q20_rule_detects_a_vendor_sdk_among_the_windows_packages`; on the real workspace, `q20_workspace_no_vendor_packages_in_the_window`, and the two name scans with the window's files.

**Not covered here.** Q15's manual part, a restore on a clean Windows computer, is done at the gate's walkthrough. The window's Welcome is covered by Q8, `link.rs` and Vitest, not by a test that drives the real window.

## T7.5 — Migrations behind a backup

- **Before Core migrates**, when the database's schema is older than the build's, it makes a backup (T7.3) and records which backup that was. If the backup fails, Core does not migrate and does not start, and the window says why.
- **A migration that fails** leaves the database as it was, as today (one transaction), and the backup stays.
- **An older Delego** on a newer database is refused, as today (`NewerSchema`). The message now names the pre-migration backup to restore if the person wants to go back.
- **Tests first** (`q16_*`):
  - a database at migration 31 (M6's last), made by a test from the migration files, is backed up and then migrated;
  - its runs and pending approvals are unchanged, and each approval still matches its digest;
  - a migration made to fail leaves the database and the backup unchanged;
  - a full disk, simulated by a failpoint at the backup, stops the start with the reason.

Done when: the tests pass and the recovery suite passes 20 consecutive runs.

**Status (8 Dec 2026).** Done, as `architecture.md` §11.1 ("Migrations, as built (M7 T7.5…)") describes. In short:
- **Before opening** (`apps/engine/src/migration.rs`). Core asks `delego_storage::pending_migrations` whether the database is older than the build. That check changes nothing and refuses a newer database or a changed history. When the database is older, Core backs it up as it is, with the kind `BEFORE_MIGRATION`. The copy uses `delego_storage::snapshot`, `VACUUM INTO` from the file, because `Database::open` would migrate it first. If the backup fails, Core stops with the reason and migrates nothing.
- **The handover.** `migration.json` names the complete backup. Once migrated, Core records the backup's row and `workspace.migrated` (the backup's id and both versions), each once. Then it rotates the backups made before a change and removes the handover.
- **A failed migration.** The transaction is rolled back, as before. Core does not start, and its reason names the backup, which is kept.
- **An older Delego.** `NewerSchema` is refused as before. The reason now names the newest `BEFORE_MIGRATION` backup this build can open, to restore into an empty folder.
- **The window says why.** The shell writes the standard error of the Core it starts to `<data folder>\logs\core-start.txt`. When that Core exits before it answers (any code except 4, "already running"), the link returns at once with Core's last line. The window shows it under "Engine not connected", with "Try again".
- **Backups and the shell.** `backup.rs` now writes a backup from a database file (`write`, `insert`, `rotate` and `data_backups`, shared with `migration.rs`). `delego-storage` gained `pending_migrations` and `snapshot`; its `Access::Copy` mode went, since `snapshot` replaces it.

Choices made where the task left room, each written in §11.1:
- **A backup is reused, not remade.** A start cut off after the backup, or whose migration failed, leaves the handover. The next start reuses that backup if it still verifies and the database is unchanged (the same version and the same head of every stream). Starting again after a failure therefore never fills the disk.
- **A backup that no longer matches** the database is left in its folder, complete but not listed, and a new one is made. A backup is never deleted when it might be the only copy of something.
- **The backup is recorded after the migration**, not before. A database older than migration 32 has no `backups` table to record it in. A crash in between is covered by the handover.
- **The test database at migration 31** is made by undoing migration 32 on a database with real work: dropping `backups` and its history row. Its schema is then compared with one built from the migration files up to 31. That way the work in it (runs, an approval) is real, and the schema is exactly M6's.
- **The window learns why at once** through Core's standard error, which the shell already starts. No new message type was needed.

**Tests.**
- `apps/engine/tests/migration.rs` (gate Q16's part, 5):
  - `q16_a_database_at_m6s_last_migration_is_backed_up_then_migrated`;
  - `q16_runs_and_pending_approvals_are_unchanged_and_each_approval_still_matches_its_digest`;
  - `q16_a_migration_made_to_fail_leaves_the_database_and_its_backup_unchanged`: a conflicting table makes migration 32 fail, the database stays the same byte for byte, and a second start reuses the same backup;
  - `q16_a_full_disk_at_the_backup_stops_the_start_with_the_reason` (failpoint `backup.copying`);
  - `q16_an_older_delego_refused_a_newer_database_names_the_backup_made_before_the_migration`.
- The recovery suite: `q16_core_killed_after_its_backup_before_migrating_migrates_behind_that_backup_next_time` (failpoint `migration.backed_up`).
- `apps/engine/tests/link.rs`: `q16_the_shell_says_why_the_core_it_started_did_not_start`. The shell's error names the newer schema version, within 20 seconds.
- `crates/delego-storage/tests/storage.rs`: `a_database_older_than_the_build_says_which_migrations_are_pending_and_changes_nothing`, `pending_migrations_refuse_a_newer_or_a_changed_database`, `a_snapshot_of_a_database_file_copies_it_as_it_is_without_migrating_it`.
- Unit tests in `migration.rs`: the handover reads back as written, and an older Delego names the newest backup it can open.
- **A race in the tests' setup, found by CI** (run 48109562117). The tests stop Core, then change its database. The stopped Core's worker ends with Core's job a moment later: here, about 50 ms in 5 starts out of 6. While it still held the database, the test's connection left the write-ahead log behind, and the test's own check ("nothing waits in the write-ahead log") failed on CI. The tests now wait until no process holds the database file (`released`) before changing it. Every check is unchanged.

**Review.** No crate the security rules name as critical changed. The migration only calls `delego_ledger::record_workspace_event`, which already existed. So no independent review was required.

**Not covered here.** Q16's manual part (installing version N, then updating to N+1) needs the installer (T7.6) and updates (T7.8), and is done at the gate's walkthrough.

## T7.6 — The installer and Delego's version

- **The workspace version becomes 0.7.0.** Each later package raises it. The version is shown in Settings and in diagnostics (T7.11).
- **The bundle target is NSIS only**, installed for the current user, needing no administrator (`bundle.windows.nsis.installMode` `"currentUser"`, as documented by Tauri v2). Today the target is `"all"`.
- **The package holds both executables**, the desktop and `delego-engine.exe` beside it, as the shell expects. The way to bundle the second (sidecar or resource) is taken from Tauri's documentation and checked on the installed folder.
- **WebView2.** Windows 11 ships the runtime, so the bootstrapper default stays (`downloadBootstrapper`). The installer adds nothing that downloads at install time unless the runtime is missing.
- **The install folder is not the data folder.**
  - Tauri's default folder for a per-user install is checked against `%LOCALAPPDATA%\Delego`, and moved if they would be the same.
  - Uninstalling never deletes the data folder.
- **Build-time downloads.** What the Tauri bundler downloads to make an NSIS installer is checked in its source. Each download and its hash is recorded in `docs/dependencies.md`, and it is pinned or verified.
- **No test-support code in the package.** The architecture test that keeps it out of release builds (`tests/architecture`, `real_workspace.rs`) covers both executables. T7.10's verifier joins its list when it exists.
- **Tests first:**
  - a script builds the package and lists what it installs and where;
  - a test installs it silently into a temporary user folder, starts it with a test data folder and finds Core healthy, uninstalls it, and finds the data folder untouched.

Done when: the package installs, starts and uninstalls on this computer in a test location (with Silviu's yes, T7.0's rule), and `README.md` says how to build it.

**Status (8 Dec 2026).** Done, as `architecture.md` §5.1 ("Installed (M7 T7.6)") describes. In short:
- **Version 0.7.0.** The version is the workspace's. `tauri.conf.json` names none, so the desktop takes its crate's. The window's `package.json` and its lock say the same, and the engine's `health.status` (shown in Settings) reports it.
- **NSIS only, for the current user.** `targets` is `["nsis"]` and `installMode` is `"currentUser"`; no administrator is needed. WebView2 uses `downloadBootstrapper`, which downloads nothing when the runtime is there.
- **Both executables.** `delego-engine.exe` is a Tauri external binary (`externalBin`), installed beside `delego-desktop.exe` with its target suffix removed, as Tauri's bundler source shows (`generate_binaries_data`). It is added only by `tauri.package.conf.json`, which `ci/package.sh` passes with `--config`. Tauri's build script (`tauri-build`) copies external binaries on every build of the desktop and fails when one is missing, so a plain `cargo build` must not see it.
- **The install folder.** Tauri's per-user default is `$LOCALAPPDATA\${PRODUCTNAME}`, which is Delego's data folder, read in its template (`installer.nsi`, line 547 at the CLI's tag). Tauri has no setting for it, so Delego's installer script is Tauri's template with that line changed to `%LOCALAPPDATA%\Programs\Delego`. Delego's hooks (`installer/hooks.nsh`) refuse a data folder as install folder and close the engine before its file is replaced or removed. Uninstalling removes only what it installed. Its "delete the app data" removes `%LOCALAPPDATA%\local.delego.desktop`, the WebView's folder.
- **Build-time downloads,** read in the bundler's source at the CLI's tag (`nsis/mod.rs`): NSIS 3.13 and `nsis_tauri_utils.dll` 0.5.3, each checked by SHA-1. `ci/package.sh` downloads them itself into `target/.tauri` (`useLocalToolsDir`) and checks the SHA-256 GitHub publishes for them, recorded in `docs/dependencies.md`. The bundler found them there and downloaded nothing more.
- **No test-support code.** The release-tree test already covered both executables. `ci/package.sh` also refuses an executable holding a string that only test-support code puts there, such as the failpoints' variable or the fake tools' names. Those strings were checked on a development build, where they are present, and on the release build, where they are not.

Choices made where the task left room:
- **A template, not a hook, for the folder.** A hook runs after the folder page, so the page would show the data folder and then install elsewhere. The one-line template is checked by a test (below), so a new Tauri CLI cannot slip in unnoticed.
- **zlib compression.** NSIS's LZMA module, Tauri's default compression, is under the Common Public License 1.0, which is outside the allow-list. zlib keeps every part of the installer under zlib/libpng, Apache-2.0 or MIT. The installer is 13 MB instead of 8 MB.
- **The engine is closed by the installer** before its file is replaced (update) or removed (uninstall), as Tauri does for the desktop. Otherwise a running Core keeps its old file, or leaves it behind.

**Tests.**
- `tests/architecture/tests/package.rs` (in `cargo test --workspace`):
  - `one_version_everywhere`;
  - `the_bundle_is_an_nsis_installer_for_the_current_user`: NSIS, per user, zlib, the template and hooks, WebView2's mode, an identifier that is not the data folder, and the engine only in the package configuration;
  - `the_installer_template_is_tauris_with_one_change`: with Tauri's line back, the body's SHA-256 is that of Tauri's file at the locked CLI. A changed byte was shown to fail it;
  - `the_installer_never_installs_into_a_data_folder`.
- `ci/package.sh`: builds the package and lists what it installs and where. It checks the rendered installer script: exactly two files copied, the desktop as the main executable, the engine as `delego-engine.exe`, per user, `downloadBootstrapper`, zlib, the folder and the hooks.
- `ci/package-install-test.ps1`, run on this computer on 8 Dec 2026 with Silviu's yes. It passed:
  - an install into a folder holding `delego.db` was refused (exit code 2) and copied nothing;
  - a silent install (`/S /NS`) into `target\package-test\install` put exactly `delego-desktop.exe`, `delego-engine.exe` and `uninstall.exe` there, registered as Delego 0.7.0;
  - the installed engine started Core on a test data folder, healthy at 0.7.0;
  - the installed desktop started Core from beside itself;
  - the silent uninstall removed the folder and its registration, and the data folder's files and hashes were unchanged.

  Afterwards no registry key, shortcut or process was left. The test refuses to run where Delego is already installed for the user, and removes the key the installer leaves (the folder chosen) when it was not there before.

**Review.** No crate the security rules name as critical changed, so no independent review was required. The package check (T7.7, T7.8) is reviewed there.

**Not covered here.** An install from the installer's own pages, with a person choosing the folder, is done at the gate's walkthrough (T7.15). So is the clean machine (T7.14). An install over an older version is T7.8's.

## T7.7 — Delego's signing key and signed packages

- **The key.**
  - A small tool generates an Ed25519 key with ring and stores it in Credential Manager (`delego/signing/release`). It prints nothing of the key; its public half goes into the source.
  - An agent may run it, as it may run a recording with a stored key (`AGENTS.md`).
- **Signing.** A script signs a package's manifest (product, version, the installer's SHA-256 and size) with the stored key. It never prints, logs or copies the key.
- **Checking** (in Core, reviewed independently): a package is accepted only if:
  - its signature verifies with the public key compiled into the running build;
  - its manifest names Delego;
  - its version is newer than the running one;
  - the installer's bytes match the manifest's hash and size.
- **Tests use a test key** that only test builds know. A test also checks that the release build holds only the release public key.
- **Losing the key** is written down plainly in `README.md`:
  - copies already installed then accept no new package; the next version must be installed by hand;
  - the key is not in any backup (T7.3).
  Rotating it is a later decision.
- **The dependency.** ring's row in `docs/dependencies.md` gains this direct use, and `cargo deny check` passes.
- **Tests first:** a good package accepted; refused, each with its reason:
  - another key;
  - one changed byte in the manifest or the installer;
  - the same or an older version;
  - a manifest for another product;
  - a signature over a different manifest.

Done when: the tests pass and the independent review's findings are fixed with tests.

**Status (8 Dec 2026).** Done, as `architecture.md` §5.1 ("Signed update packages") describes. In short:
- **One file.** ADR-030 has the person choose a file, so a package is one: `DELEGOPK`, the manifest's length, the manifest (JSON: format, product, version, the installer's size and SHA-256; unknown or repeated fields refused), a 64-byte Ed25519 signature over a fixed context line and the manifest's exact bytes, then the installer. `crates/delego-package` makes and checks it and depends on no other Delego crate, so the review covers all of it.
- **The check.** Read once, from start to end. Nothing in the manifest is believed before the signature verifies. Then the product, a version newer than the running one (MAJOR.MINOR.PATCH, by number), and an installer of exactly the manifest's size and SHA-256 with nothing after it. Each refusal has a code and a sentence: `not_a_package`, `bad_signature`, `malformed`, `other_product`, `not_newer`, `installer_changed`, `unreadable`. `ctl package check <file>` runs it without Core and prints the key the build trusts.
- **The keys.** A release build trusts only `RELEASE_PUBLIC_KEY_HEX`. The engine trusts the test key only with `dev-fakes`; its seed is in the source behind the test-only feature `test-key`. `ci/package.sh` refuses a release engine without the release key, and a release executable holding the test key's public half or either test seed. The seed was seen in a development engine and not in the release one.
- **The release key.** `delego-signer key generate` made it on this computer on 8 Dec 2026: 32 bytes from ring's system random source, stored as `delego/signing/release`. Its public half is `d3b3216406c1a5bebf427450356fa20f32022acc4b7133e4a81c3f965322015e`. Nothing of the private half was printed.
- **Signed.** `bash ci/sign-package.sh` signed `Delego_0.7.0.delego-package`. The release engine verified its signature and refused it only as not newer than itself (`not_newer`); a development engine refused it as `bad_signature`. T7.8 builds and signs 0.7.0 again with the update path; that one is the gate's version N.
- **Docs.** `README.md` ("Sign the update package": the key, and what losing it means), `security.md` (§12 and three threat rows), `dependencies.md` (ring's direct use; `cargo deny check` passes), `AGENTS.md` (commands; `delego-package` among the code reviewed independently), `docs/review/security-review.md`.

**Tests.**
- `crates/delego-package` (in `cargo test --workspace`), written first and seen failing:
  - a good package is accepted;
  - refused with `bad_signature`: another key, either way round; every byte of the manifest changed one at a time; a changed signature byte or manifest length; a real signature over another manifest, or made without the context line;
  - `installer_changed`: a changed installer byte at its start, middle and end; an installer one byte short or long;
  - `not_newer`: the same version and three older ones;
  - `other_product`: four products that are not exactly `Delego`;
  - `malformed`, for a signed manifest this build cannot read;
  - `not_a_package`, for files that are not packages.
- `apps/engine/tests/package.rs`: every build prints the key it trusts (the release key, or the test key with `dev-fakes`); with the test key, a newer package is accepted and each refusal reaches `ctl` with its reason.
- `tools/package-signer`: a key stored, read back and never replaced; two keys differ; a missing key signs nothing; signing only with the key the source trusts, only the installer named for the version, and only the one `ci/package.sh` checked.
- `q07_rule_release_detects_the_package_test_key`.

**Review.** An independent reviewer, an agent started without this work's context, reviewed the working tree against 03aea9d following `docs/review/security-review.md`. It found no way to have a forged, cut, extended, reordered or re-signed package accepted, nor for a release build to trust the test key. Its findings, each verified and fixed:
1. **Important.** `ci/sign-package.sh` signed whatever installer was in place, also one that failed a check of `ci/package.sh` that does not remove it. A signature cannot be withdrawn. Now `ci/package.sh` writes `<installer>.checked`, with the installer's SHA-256, only after every check passed, and removes an earlier one before building. The signer signs only bytes with that SHA-256, and `ci/sign-package.sh` deletes a package the release engine refuses. Test: `only_an_installer_that_ci_package_sh_checked_is_signed`, which failed before the fix.
2. **Minor.** The signer read the installer twice (to hash it, then to copy it), and left a package its own check refused. Now the installer is read once, the package is made beside its place, and it is moved there only after it checks; otherwise it is removed. Tests: `a_package_is_built_from_one_read_of_its_installer`, and the cases of finding 1, which leave no file. A change between two reads cannot be made to happen in a test; with one read it cannot happen.
3. **Minor.** Two tests passed for the wrong reason: a manifest length over the limit was refused because the file ended, not because of the limit, and an empty installer was not tested. The over-limit case now has room for such a manifest and its signature. A signed manifest naming 0 bytes is refused as `malformed`. Both failed with the limit or the zero check removed.
4. **Minor.** Two `key generate` at once could both find no key and both store one; Credential Manager replaces silently. Now the look and the store happen under one lock file. Test: `two_generations_at_once_store_one_key` (four at once). It stored two keys before the fix and passed ten runs in a row after it.
5. **Minor.** `Accepted` had public fields, so any code could make one without a check. Its fields are now private, behind getters. A `compile_fail` doctest makes one by hand, and compiled before the fix.

The reviewer also said that the signer's copies of the key are overwritten only as far as this program holds them: Windows' read path and ring's key pair keep theirs until the process ends. `security.md` now says so; any program of the same user can read the credential anyway.

**For T7.8, from the review.** `Accepted` describes the bytes as they were read, not the file afterwards: Rust opens files on Windows with sharing that lets others write. So T7.8:
- takes the installer from `installer_offset()` for `installer_bytes()`, hashing it as it copies it out, and compares it with `installer_sha256()` and the size;
- hashes the copied `.exe` once more in the shell right before starting it, ideally through a handle that blocks writes until the process starts;
- shows `version()` from the signed manifest, never from the file name;
- puts the version, size and SHA-256 in the approval's digest;
- passes the engine's own version as the running one, never a value from input.

Every package signed stays installable on every older build; a package is therefore signed only from a checked installer (finding 1).

## T7.8 — Updates from a file (ADR-030)

- **Settings → Updates → "Install an update from a file…"**, through the Windows open dialog.
- **Core checks the package** (T7.7) after copying it into `<data dir>\updates`, so what is installed is the copy it checked.
- **The native confirmation** names the running version and the new one, says the package is signed with Delego's key, and says that work in progress pauses and continues after.
- **On yes:**
  1. Core records the intent and makes a backup (T7.3).
  2. Core and its worker stop, as a shutdown that recovery already handles.
  3. The shell checks the copied installer's hash once more, starts it silently, and exits.
  4. The new version starts by itself. How the installer starts it is taken from Tauri's and NSIS's documentation.
  5. Core migrates behind its own backup (T7.5) and recovers.
- **What must not be lost** (Q16):
  - runs in flight resume;
  - pending approvals stay pending for the same digest;
  - an operation whose effect is unknown is reconciled, never retried.
  If the new version changes a tool's contract so that an old digest no longer matches, the approval is not silently dropped. The window says that it needs a new approval and why.
- **Same-user malware** that swaps the copy between the check and the start is outside the pilot's claims (`architecture.md` §3). The second hash check narrows that window.
- **Tests first** (`q16_*`):
  - the check's refusals reach the window with their reasons;
  - with a test key, a development build's update path, up to the point where the installer would start, records the intent, makes the backup and stops cleanly;
  - after a restart on a newer build fixture, runs and approvals are as they were.
  The full install from N to N+1 is the clean-machine job (T7.14).

Done when: the tests pass, the independent review is done, and package 0.7.0 is built and signed. It is kept as the gate's version N.

**Status (9 Dec 2026).** Done, as `architecture.md` §5.1 ("Updates from a file") describes. In short:
- **The window.** Settings → Engine → Updates shows the version that runs and how the last update ended, with its reason, and has "Install an update from a file…". The shell's open dialog chooses the file (`update_choose` takes no arguments). A refusal is shown as Core gives it.
- **Core's check, on its own copy** in `<data dir>\updates`. It is T7.7's check, with the key the build trusts and Core's own version. Then `delego_package::extract_installer` takes the installer out at `installer_offset()`, exactly `installer_bytes()`, hashing it as it copies, into a new file `Delego_<version>_setup.exe`; a size or SHA-256 that differs from the signed manifest leaves no file. The copy is removed. Core keeps, in memory, the one package it checked last.
- **The confirmation** names both versions, the key ("Delego's key", or "Delego's test key (a development build)"), the installer's size and SHA-256, and what happens. `update.install` names that check's id, version, size and SHA-256 (`change_subject`). Core refuses any other, and refuses it from `ctl` in a release build.
- **On yes, Core:**
  1. hashes the installer again;
  2. records `workspace.update_started`;
  3. stops its worker (`WorkerControl`: asked, killed, waited for, up to 30 s), so the backup holds every effect recorded and none is made after it;
  4. makes a `BEFORE_UPDATE` backup and records `workspace.update_ready`;
  5. answers `update.ready`;
  6. stops once the shell has closed the connection.

  If the worker does not stop in time or the backup fails, Core records `workspace.update_ended` (`NOT_STARTED`), starts its worker again, and goes on.
- **One at a time.** A package's check and an install hold one lock, never waited for: a second check, or an install while a check runs, is refused with its reason. So no check removes or replaces the installer an install is about to start, and none begins once Core stops for an update.
- **The shell.**
  - It opens Core's process while connected (`delego_win::ProcessWaiter`) and waits up to 60 s for it to end. Meanwhile its link starts no Core and reaches none: the flag is set under the lock that starts Core, and a request already in its retries looks at it again before each try.
  - It opens the installer with `FILE_SHARE_READ` only and checks its size and SHA-256 against Core's record.
  - Holding that handle, it starts `"<data dir>\updates\Delego_<version>_setup.exe" /S /R /ARGS --data-dir "<data dir>"` outside its job (`delego_win::spawn_outside_job`), then exits. Backslashes at the folder's end are doubled, so the closing quote stays one (`D:\` gives `"D:\\"`).
  - Inside a job it cannot leave, where closing the job would stop the install half way, it starts nothing, and the window says so: open Delego from the Start menu and install the update again.
- **The installer's arguments**, from the documentation:
  - `/S` runs an NSIS installer silently (NSIS Users Manual §3.2).
  - Tauri's template reads `/R` and `/ARGS` in `.onInstSuccess` with FileFunc's `GetOptions` (NSIS Appendix E.1.12). Only in silent or passive mode, and only after an install that succeeded, it starts the app with `/ARGS`'s value. An install that fails starts nothing.
  - In silent mode, the template's `CheckIfAppIsRunning` closes a running Delego through the Restart Manager.
- **The next start** records once how the update ended (`INSTALLED`, `NOT_INSTALLED` or `NOT_STARTED`) and empties the updates folder. A workspace restored from a backup made during the update (`BEFORE_UPDATE`, or the new version's `BEFORE_MIGRATION`) holds the update's start and not its end, and cannot know how it ended: it records `RESTORED` and says so.
- **A tool changed by the new version.** `grants::needs_new_approval` compares the approval's subject with the tool as this build has it, and names what changed: version, class, egress, or "no longer in Delego". `approval.pending` carries that reason, and Core refuses to approve with it (`conflict`). The card shows it and offers only Deny.
- **For the tests**, two development knobs (`dev-fakes` only):
  - `dev-version` in the data folder makes a development build play a newer version;
  - `DELEGO_DEV_FAKE_TOOL_VERSION` changes the fake tools' version.
- **Corrected while writing the docs.** The confirmation first said that the old version starts again if the installer does not finish. Tauri's template starts Delego only after an install that succeeded. So the confirmation now says Delego does not start again by itself; once opened, it says how the update ended.

**Tests.**
- `apps/engine/tests/update.rs`, written first and seen failing. They run through `ctl link-probe`, which runs the shell's own `install_update` and records the installer it would have started:
  - `q16_the_checks_refusals_reach_the_window_with_their_reasons`;
  - `q16_an_update_records_its_intent_makes_a_backup_and_stops_core_and_its_worker`;
  - `q16_an_update_the_installer_did_not_finish_is_said_at_the_next_start`;
  - `q16_a_backup_that_fails_installs_nothing_and_core_goes_on`, which since the review also approves the waiting run afterwards and sees it finish, so the worker runs again;
  - `q16_an_approval_whose_tool_changed_in_the_new_version_says_it_needs_a_new_approval`;
  - from the review: `q16_the_worker_stops_before_the_backup_made_before_an_update`, `q16_an_update_is_not_installed_while_another_package_is_checked` and `q16_a_workspace_restored_from_the_backup_made_during_an_update_says_so`.
- In the recovery suite, `q16_an_update_to_a_newer_build_loses_no_run_or_approval_and_reconciles_a_cut_off_effect`. When Core stops for the update, one run waits for its approval, one is in its model call, and one has made its effect but not recorded its answer. After a restart as the newer build:
  - the effect cut off is reconciled, not made again;
  - the run that was in its call finishes;
  - the approval still waits for the same digest, and works once;
  - every run finishes, and no operation is left unfinished.
- `crates/delego-package`:
  - `the_installer_is_taken_out_exactly_as_the_signed_manifest_names_it`;
  - `an_installer_changed_after_the_check_is_not_taken_out`;
  - `an_installer_cut_short_after_the_check_is_not_taken_out`;
  - `an_installer_is_never_taken_out_over_an_existing_file`.
- `crates/delego-win`:
  - `a_running_process_is_waited_for_until_it_ends`;
  - `a_process_that_does_not_exist_cannot_be_opened`;
  - from the review: `an_installer_is_never_started_inside_a_launcher_job_that_forbids_breakaway` and `an_installer_leaves_a_launcher_job_that_allows_breakaway_and_survives_it`.
- The shell (`crates/delego-client`):
  - `q08_an_update_is_chosen_only_in_the_shells_dialog`;
  - `the_installer_runs_silently_and_starts_delego_again_on_the_same_data_folder`, with a folder that ends in `\` and a drive root since the review;
  - `link::tests::no_core_is_started_once_an_update_is_asked_for`, from the review;
  - `an_installer_name_from_core_is_a_plain_file_name`;
  - `the_installer_is_held_against_writers_and_checked_before_it_starts`;
  - `the_update_confirmation_says_both_versions_the_key_and_what_happens_to_the_work`.
- Core (`apps/engine/src/update.rs`):
  - `q08_an_update_installs_only_with_the_native_confirmation_of_that_very_update`;
  - `the_subject_is_the_protocols_change_subject`.
- `apps/engine/src/grants.rs`: what changed, named for a new version, class or egress, and for a tool that is gone.
- The desktop's `q08_an_update_is_installed_only_from_the_shells_dialog_after_its_native_confirmation`, and the protocol's round trip of the new messages.
- The window's fast tests:
  - `src/updates.test.tsx`: the last update's words, every refusal's, and the card;
  - `src/approvals.test.tsx`: an approval whose tool changed shows Core's reason and can only be denied.

**Review.** An independent reviewer, an agent started without this work's context, reviewed the working tree against 1b19fee following `docs/review/security-review.md`. It found no way to start anything but the confirmed installer, to lose a run or an approval, or to retry an operation whose effect is unknown; no critical or important finding. Its nine minor findings, each verified:
1. **The installer's command line broke for a data folder ending in `\`** (`D:\`, or `--data-dir D:\DelegoData\`): by Microsoft's argument rules `\"` is a quote, so the new version would have started on `D:\DelegoData"`. Fixed: `installer_arguments` doubles the final backslashes. Both cases added to `the_installer_runs_silently_and_starts_delego_again_on_the_same_data_folder`, which failed before the fix.
2. **After a restore, `settle` recorded a wrong outcome.** The `BEFORE_UPDATE` backup holds the update's start and not its end: restored and started on N+1, the workspace recorded `NOT_STARTED`; N+1's `BEFORE_MIGRATION` backup restored on N would have recorded `NOT_INSTALLED`. Fixed: an update with a `workspace.restored` after its start is recorded as `RESTORED`, with a reason that says how the update ended is not known; the window shows it. Test: `q16_a_workspace_restored_from_the_backup_made_during_an_update_says_so`, which recorded `NOT_STARTED` before the fix.
3. **A check already running when an install began went on**: it could remove or replace the confirmed installer and set the checked package again after Core decided to stop. It failed closed at the shell's hash check, but §5.1's "checks no other package" was not true. Fixed: one lock, never waited for, held by a check and by an install up to Core's answer. Test: `q16_an_update_is_not_installed_while_another_package_is_checked`, with a failpoint (`update.checking`) that holds a check and a probe mode (`confirm-when-released`) that confirms only when told. Before the fix, the install was not refused while the check was held.
4. **The link could still start a Core during an update**: `updating` was looked at only when `connect` began. Fixed: it is set under the lock that starts Core, looked at again under that lock, and before every retry. Test: `link::tests::no_core_is_started_once_an_update_is_asked_for`, which before the fix went on to start the engine.
5. **The `BEFORE_UPDATE` backup was made while the worker ran**, so an effect made between the backup and the worker's stop was not in it, and restoring that backup could make it again. Fixed: the worker stops before the backup; when the update does not go on (the worker did not stop, or the backup failed), the supervisor starts it again (`WorkerControl::resume`). Tests: `q16_the_worker_stops_before_the_backup_made_before_an_update` (a failpoint holds the backup; one worker still ran before the fix, none after), and `q16_a_backup_that_fails_installs_nothing_and_core_goes_on`, extended to approve the waiting run after the failed update and see it finish.
6. **The installer could stay in the shell's job**: `spawn_detached` starts a program inside the job when the job forbids leaving it, and closing that job would kill the installer half way. Fixed: `delego_win::spawn_outside_job` starts it outside the job or not at all, and the window says why. Tests: `an_installer_is_never_started_inside_a_launcher_job_that_forbids_breakaway`, which with `spawn_detached` in its place fails (`outside=started`), and `an_installer_leaves_a_launcher_job_that_allows_breakaway_and_survives_it`.
7. **A test relied on a wrong comment**: `a_process_that_does_not_exist_cannot_be_opened` opened id 7, and Windows ignores a process id's two low bits. Verified with PowerShell: `$PID+1` and `$PID+3` open the shell itself, and 7 opens System (access denied for a normal user; an administrator might open it, as on CI). Fixed: the test opens id 0, which Windows refuses as an invalid parameter.
8. **`ci/package.sh` did not look for the two new development knobs.** Both were compile-gated, but nothing would catch a lost `cfg`. Fixed: `dev-version` and `DELEGO_DEV_FAKE_TOOL_VERSION` are in its `test_markers`; the debug engine holds both, the release one neither.
9. **Clarity.** M6's `plan.start` comment in `change_subject` sat above the new update arm: moved back. `copy_in` returned a `String` never used: now `()`. `update::may_install` repeats `approvals::may_change`: kept, because `may_change`'s messages and codes name data changes, and an update's refusal must say `confirmation_required` for an update.

**Not covered here.**
- The install itself, from version N to N+1 with the real installer, is the clean-machine job (T7.14). If the CI runner starts programs in a job that forbids leaving it, the shell refuses to start the installer there (finding 6), and T7.14 must start Delego another way.
- There is no window test of the dialog: the path from the dialog to the confirmation is the Q8 tests' and the shell's.

**After T7.8: five messages with a row of spaces (9 Dec 2026, Silviu's yes).** Found while finishing T7.8. Earlier edits made by script had lost the `\` of five line continuations and kept the next line's indentation, so five messages showed a row of spaces in the middle of a sentence: a skill that asks for an unreviewed server tool (`library.rs`), a pin that no longer matches (`worker.rs`), a routine's inbox line and a stored key that could not resume runs (`shell.rs`), and a provider id taken before (`delego-ledger`'s `events.rs`, its message text only). A test's SQL (`delego-ledger/tests/providers.rs`) had the same fault, without effect. All six are fixed. A new architecture rule, `check_stray_spaces_in_strings` (run on the workspace by `no_row_of_spaces_inside_a_string_literal`), refuses a row of 12 or more spaces after another character on one line of a string literal. It failed on exactly these six before the fix. It skips comments, raw strings and character literals, and it reads `\r\n` and `\n` line ends alike. Columns aligned inside our strings use at most eleven spaces. Two tests had `"\n"` and `"\n\n"` written out as line breaks; they now use the escapes.

The `delego-ledger` change was reviewed independently like any change to that crate: an agent started without this work's context reviewed the working tree against 8f5dcb0 following `docs/review/security-review.md`. It found the ledger change to be the message text only, with no caller or test comparing that text, and each restored message to read as one sentence with single spaces. On the new rule it found one real gap: a raw C string (`cr#"…"#`) was not recognised, so a quote inside one could make the rest of the file read wrongly. Fixed, with a case that failed before the fix. Its other notes were kept as they are, and the rule's comment says so: spaces before a `\` are reported, because they stay in the string; nested block comments are not handled, and our code has none; a lost continuation that also keeps the line break is not caught.

## T7.9 — Retention

- **Run payloads are deleted 90 days after the run ends** (Silviu, T7.0). This covers:
  - model messages and tool results (`payloads`);
  - sealed opaque state;
  - a plan run's notes (M6, ADR-034).
  Each deletion leaves a tombstone with the payload's hash, so `events verify` still passes.
- **Kept:** the run, its events, its summary, the artifacts it produced, and memory the person kept.
- **A memory item that rests on a deleted note** keeps its own statement. Its page says that its source was deleted (`architecture.md` §18: "triggers review of dependent memory").
- **Documents and sources** are not run payloads. They stay until the person removes them.
- **Logs** are deleted after 30 days.
- **Backups** follow T7.3's rule. Settings says honestly that a deleted payload stays in a backup until that backup is replaced, and in any copy made elsewhere.
- **Settings → Retention:** 30 days, 90 days, a year, or never. The change is a setting the person makes in the window. It widens nothing.
- **Core sweeps once a day**, in short transactions: never one long one, and never one held across anything slow. It records each sweep (how many payloads, which rule). A sweep cut off by a crash continues the next time.
- **A migration** adds the tombstones and the retention setting. This is the migration N+1 applies at the gate (T7.14).
- **The ledger changes**, so they are reviewed independently.
- **Tests first:**
  - a run that ended 91 days ago (Core's test clock) loses its payloads and keeps its events, summary and artifacts, and its chain verifies;
  - one that ended 89 days ago keeps everything;
  - a run still going is never swept;
  - a payload a running backup still copies is not deleted until the backup ends;
  - "never" sweeps nothing;
  - a crash mid-sweep (a failpoint) leaves only whole deletions, and the next sweep finishes the work.

Done when: the tests pass, the review is done, and `architecture.md` §18 says what was built.

**Decisions (Silviu, 9 Dec 2026).**
- The receipt of an action outside the computer (R3) is kept: "Le păstrez (Recomandat)".
- A run's questions and the person's answers are deleted with its content: "Da, se șterg (Recomandat)".

**Status (9 Dec 2026).** Done, as `architecture.md` §18 ("As built (M7 T7.9)") describes. In short:
- **Migration 0033** adds four tables:
  - `payload_tombstones`: a deleted payload's id, SHA-256, media type, size, what is kept of it (a model answer's usage), the rule and the time;
  - `note_tombstones`: a deleted plan note's place, its step, run and class, and the SHA-256 of its text;
  - `content_deleted`: each run and plan run whose content went, once;
  - `retention_settings`: the rule, 30, 90 or 365 days, or NULL for never; no row is 90 days.
- **`delego-ledger::retention`.**
  - What a run's content is: `operation.succeeded` payloads, the questions (`run.waiting` for `USER_INPUT`) and the answers (`run.input_provided`). R3 receipts stay. The class comes from `operation.proposed`'s `tool.class`, or for an older operation from what authorised it: an approval's subject, or a grant's tool and the run's pinned class. A tool operation whose class cannot be told keeps its receipt.
  - Which runs are due: ended (by the event that ended it) the rule's days before, not a step or item of a plan run still going, not deleted before. A plan run is due once it ended the rule's days before and every run of its steps ended.
  - One run's deletion, or one plan run's notes, is one transaction. It checks the run is still due and the rule unchanged, writes the tombstones, deletes the payloads, and records the run in `content_deleted`. A plan run's deletion also takes the words out of the notes pinned in its step runs' configurations.
  - The rule, read and set, each change a `retention.set` event; a sweep recorded as `retention.swept`.
- **Memory.** A memory item proposed from a note says `source_deleted` once the note was deleted; its own words stay. A deleted note proposed again answers the item made from it, or says it was deleted.
- **Storage.** Every connection sets `secure_delete`, so what is deleted is overwritten in the file.
- **Core's sweep** (`apps/engine/src/retention.rs`).
  - Due a day after the last sweep, or after the workspace was made. A failed one is tried again after an hour.
  - It holds the content store for deletion, so it waits for a backup that copies.
  - One transaction per run and per plan run; failpoint `retention.deleted` after each. A deletion that fails (failpoint `retention.deleting` in a test) is counted in the sweep's `failed` and tried again at the next sweep; the sweep goes on.
  - It deletes the log files more than 30 days older than its day, never today's or yesterday's by the computer's clock, and only files named as Delego names them.
  - `dev-retention-clock` in the data folder is its time in a development build; `ci/package.sh` looks for that name, and for `dev-backup-clock` (T7.3's, which it did not look for), in the release build.
- **Logs.** Each role now writes `<role>-YYYY-MM-DD.log`, one file per UTC day (`delego-observability::daily`). The engine's tests read a role's log through `common::role_log`.
- **T7.5's migration tests**, and the recovery suite's `q16_core_killed_after_its_backup_before_migrating_migrates_behind_that_backup_next_time`, make M6's database by undoing migration 33 too: it adds only retention's four tables, empty in a workspace less than a day old.
- **Readers of deleted content.** `run check` (a check by code reads the tool receipts), saving a plan proposed by a planning run (it reads that run's receipts) and enabling a Studio skill whose passed trials were swept are refused for a run whose content was deleted, with that reason. A plan run still going is never swept, so a plan's limits, counted from its steps' receipts, are never short.
- **Protocol.** `retention.get`, `retention.set` and `retention.state` (the rule as `DAYS_30`, `DAYS_90`, `DAYS_365` or `NEVER`, the choices, logs' 30 days, the last sweep). `run.state` has `content_deleted`, a plan run's view has `notes_deleted`, and a memory item's note has `source_deleted`.
- **`ctl retention show | set 30|90|365|never`.** The shell's `retention_get` and `retention_set` take one of the four rules and nothing else.
- **The window.** Settings → Engine → Retention: the four rules (set at once, no confirmation), what goes and what stays, that a backup made before keeps what was deleted until it is replaced, and so does any copy, logs' 30 days, and the last sweep. A run's conversation, a plan run and a kept fact from a deleted note each say what was deleted and when.

**Tests.**
- `crates/delego-ledger/tests/retention.rs`, written first:
  - `a_runs_content_goes_after_the_rule_and_its_record_stays`: the model's answer, the tool's result, the question and the answer go; the R3 receipt, the decisions, the summary and the events stay; usage is kept; `verify_chain` passes; a second sweep takes nothing;
  - `a_run_that_ended_less_than_the_rule_ago_keeps_everything`;
  - `a_run_that_has_not_ended_is_never_swept`;
  - `an_operation_proposed_before_tools_were_recorded_is_told_by_what_authorised_it`: an approval for R3, a grant for an R3 tool, a class default;
  - `the_rule_is_90_days_until_the_person_chooses_another_and_only_a_choice`;
  - `a_sweep_is_recorded_with_its_rule_and_counts`;
  - `a_plan_runs_notes_and_its_steps_content_go_only_once_it_ended`, with the kept fact's `source_deleted`;
  - from the review: `a_deleted_payloads_words_are_gone_from_the_database_file`, `a_rule_changed_during_a_sweep_stops_its_deletions`, `a_run_with_nothing_to_delete_is_not_said_to_have_lost_any`, `the_sweeps_lookups_read_one_stream_by_its_index`, `a_plan_run_stopped_while_a_step_still_runs_keeps_its_notes_until_that_run_ends`, and the plan test extended (pinned copies, the rule, a deleted note proposed).
- `apps/engine/tests/retention.rs`, through `ctl` with Core's retention clock, written first:
  - `t79_a_runs_content_goes_91_days_after_it_ended_and_stays_at_89`: at 89 days everything stays; at 91 the content goes, events, summary and artifacts stay, `events verify` passes, and `run show` says when;
  - `t79_a_run_that_has_not_ended_is_never_swept`;
  - `t79_never_deletes_nothing_and_the_rule_is_one_of_four`;
  - `t79_a_sweep_waits_for_a_backup_that_still_copies` (failpoint `backup.copying`);
  - `t79_a_sweep_cut_off_leaves_whole_deletions_and_the_next_finishes` (failpoint `retention.deleted`): after the crash each run is whole, deleted or not, no sweep is recorded, and the next sweep finishes;
  - from the review: `t79_a_run_that_cannot_be_deleted_now_stops_nothing_else_and_is_tried_again` and `t79_what_needs_a_deleted_runs_content_says_it_was_deleted`;
  - `t79_logs_go_30_days_after_their_day`: a log 35 days old goes, one 25 days old stays, today's and yesterday's by the computer's clock stay even 91 days ahead, and other files stay. The 30-day line itself is `a_log_goes_after_more_than_thirty_days`'s.
- `crates/delego-observability/src/daily.rs`: `dates_and_days_agree`, `only_a_log_file_delego_wrote_has_a_day`, `a_log_goes_after_more_than_thirty_days`.
- The shell: `retention_is_one_of_four_rules`, `keeping_a_memory_whose_note_was_deleted_says_so`. The desktop's Q8 map has both commands. The protocol's round trip has the new messages and fields.
- The window's fast tests, `src/retention.test.tsx`: the rules' and a sweep's words, the card (its four rules, what stays, the backups' truth), a rule set with no confirmation, and what a run, a plan run and a kept fact say once content was deleted.
- Mutation checks: every changed condition of `delego-ledger::retention` (6) and of Core's sweep (3), each changed by hand, failed a test.

**Review.** An independent reviewer, an agent started without this work's context, reviewed the working tree against eeb75d5 following `docs/review/security-review.md`, with the ledger (`retention.rs`, `memory.rs`, migration 0033) as its focus and Core's sweep as its caller. It found the chain, the tombstones, what is content, the R3 receipts, the due conditions, whole deletions, the rule's checks and the SQL to hold; no critical finding. Its four important and four minor findings, each verified:
1. **Deleted words stayed in `delego.db`'s free pages**: SQLite does not overwrite what it deletes unless `secure_delete` is on. Its scratch test found the model's answer in the file after the sweep. Fixed: every connection sets `secure_delete` (`delego-storage`). Test: `a_deleted_payloads_words_are_gone_from_the_database_file`, which closes every connection and searches the file's bytes; it failed before the fix, and finds the kept R3 receipt as a control.
2. **A plan note's text stayed in its step runs' pinned configurations** (`plan.notes`, M6 T6.3). Fixed: deleting a plan run's notes takes `text` and `passage` out of those copies, which keep their place, step, kind and class. A plan run is due only once every run of its steps ended too, since stopping a plan run ends it before Core cancels its runs, and a run that may still read the notes is never changed. Tests: the plan test now pins two notes in a step run and finds no word of them after the sweep; `a_plan_run_stopped_while_a_step_still_runs_keeps_its_notes_until_that_run_ends` failed before the fix.
3. **A rule changed during a sweep did not stop it**: the rule was read once, at the start. Fixed: each deletion's transaction reads the rule again and deletes nothing if it changed; a shorter rule deletes at the next sweep. Tests: `a_rule_changed_during_a_sweep_stops_its_deletions` and the same in the plan test; both failed before the fix.
4. **Long transactions**: the class lookups for each tool receipt (`last_payload_of`) scanned the whole events table, measured at 284-491 ms each on 270,000 events. Fixed: the lookups read the run's own stream (`OPERATION_PAYLOAD`, through `events_by_stream`). Test: `the_sweeps_lookups_read_one_stream_by_its_index`, which reads SQLite's query plan; it failed with the old query, which used no index.
5. **`kept_of_receipt` was unused, and its comment said a plan counts what its steps used from it**, which no code did (a plan run still going is never swept). Removed; the migration's comment says what the kept usage is: part of the run's record of what it used. The ledger test reads the tombstone's row.
6. **Misleading refusals.** Saving a swept planning run's proposal said its check by code failed; enabling a Studio skill whose passed trial was swept said no trial passed; proposing a deleted note as memory said the plan run had no such note; a run swept with nothing to delete was said to have lost its content. Fixed: the retention reason comes first in each, a deleted note answers the fact made from it, and `content_deleted` is `None` when nothing was deleted. Tests: `t79_what_needs_a_deleted_runs_content_says_it_was_deleted` (its first refusal failed before the fix), `a_run_with_nothing_to_delete_is_not_said_to_have_lost_any` (failed before the fix), and the plan test's proposals of a deleted note.
7. **One run whose deletion failed stopped all retention**: the sweep ended at the error, before the logs and its record, and every retry stopped at the same run. Fixed: such a run is logged, counted in the sweep's `failed` and left for the next sweep; the sweep goes on, and Settings says how many. Test: `t79_a_run_that_cannot_be_deleted_now_stops_nothing_else_and_is_tried_again` (failpoint `retention.deleting`), which failed before the fix; the window's test of the sweep's words too.
8. **The scheduler's look at the last sweep sorted the whole workspace stream every second** (47 ms at 20,000 events). Fixed: `LAST_SWEEP` reads the stream newest first through its index, with no sort; the same query-plan test checks it.

It also noted, as no finding, that the window alone sets the rule to 30 days with no native confirmation, so the next sweep deletes content 30 to 90 days old. That is the accepted decision: the rule widens nothing.

**Not covered here.**
- The text of a coordinator's issues and moves (M6) is the plan run's record, not notes, and is kept.
- A note the person proposed as memory and never kept, or rejected, keeps its words in Library → Memory: the person copied it there, and memory has its own lifecycle (M5 T5.7).
- There is no test of Settings → Retention in the real window: the window's fast tests and the Q8 command map cover it, and the walkthrough (T7.15) looks at it.
- Log files named as before T7.9 (`core.log`) are not deleted: no install wrote them outside tests and development folders.
- A backup holds the content lock while it copies files, not while it writes its manifest. The manifest lists files already copied, so a sweep after the copy changes nothing in it.

## T7.10 — Run bundle export and its verifier (Q21, bundle)

- **`run export <id> <folder>`**, and "Export proof…" on a run's page, through the Windows save or folder dialog. The bundle is a folder (`architecture.md` §15.1) holding:
  - the run's events, and its plan run's if it was a step;
  - the payloads still kept;
  - the context manifests and receipts;
  - the artifacts it produced, with their hashes;
  - a manifest with the chain head, Delego's version and the time of export.
- **A small verifier** checks a bundle with nothing else installed. It is a separate executable that uses only the canonical JSON and hashing code Delego already has, plus a written procedure (`docs/bundle.md`) that someone can follow with any SHA-256 tool and RFC 8785.
- **It reports the first thing that does not verify:**
  - an event changed, deleted, inserted or reordered;
  - an artifact changed;
  - a missing file;
  - a manifest head that does not match.
- **The chain head** in an older bundle also lets `events verify <run> --head <bundle>` see newer events cut off in the database, which the chain alone cannot see (`architecture.md` §15.1).
- **What a bundle holds** is the run's own data, at its data class. The export says so before writing, and writes only where the person chose.
- **Tests first** (`q21_bundle_*`): an untouched bundle verifies; each tampering above is reported at its first broken item; the verifier runs from another folder with no data folder; a bundle exported before a retention sweep still verifies after it.

Done when: the tests pass and `quality-gates.md` names the bundle tests.

**Decisions (Silviu, 9 Dec 2026).**
- **A plan step's bundle** holds its plan run's events with their content, except the notes other steps posted ("Structura + notele pasului"). The plan's chain verifies whole. Another step's note is listed as left out, and its hash stays in the chain.
- **The verifier, `delego-verify.exe`,** is built by `ci/package.sh` beside the installer, and the installer puts it beside Delego ("Separat și în instalare"). Whoever is given a bundle can be given the verifier too, and it needs nothing installed.

**Decisions (Silviu, 10 Dec 2026), from the review below.**
- **Retention keeps an output's write receipt** ("Le păstrăm"). It names the output (id, path, version, type, size, SHA-256) and holds nothing the output does not keep, so every output in a bundle stays tied to the chain after a sweep.
- **A plan step's bundle leaves out the moves another task made** ("Afară, ca notele"), as it does their notes: a coordinator's move may hold its model's words, of another data class.

**Status (9 Dec 2026; the review's fixes 10 Dec 2026).** Done, as `architecture.md` §15.1 ("As built (M7 T7.10)") and `docs/bundle.md` describe. In short:

- **One definition of the chain.** An event's hash, and a stream's genesis hash, moved from the ledger to `delego_domain::chain`. The ledger and the verifier both call it. The ledger's `event_chain` tests pass unchanged, and one pins the exact document hashed.
- **The export.**
  - `delego_ledger::run_export` reads, in one read transaction: the run, its data class, its stream with each payload or its tombstone, its plan run's stream if it was a step, and the artifacts it produced.
  - A payload that is neither there nor deleted under retention makes no export.
  - In a plan step's bundle, a `plan.note_posted` whose `run_id` is another run is left out.
  - Core (`apps/engine/src/bundle.rs`) accepts only a full path to an existing folder outside the data folder. It holds the content store for a copy, writes `delego-proof-<UTC>-<run's first 8>` through `delego_bundle::write`, and records `run.exported` on the workspace's stream.
  - `delego_bundle::write` writes `.partial-<name>`, verifies it, then renames it. A bundle that would not verify is removed.
- **The verifier.** `crates/delego-bundle` (lib and `delego-verify`) depends only on `delego-domain`, serde_json and sha2. It exits with 0 when the bundle verifies, 1 when it does not, and 2 on a usage error. It is added to the dependency matrix and to the release binaries' no-test-code check (`RELEASE_BINARIES`), as T7.6 said it would be.
- **`events verify <run> --head <bundle>`.** `ctl` checks the bundle first and sends Core the head it recorded for that stream. `delego_ledger::head_problem` then says whether the stream still holds that event with that hash. If it does not, the report is "…the chain ends at seq N: its newest events were cut off", or, for another hash at that seq, "…rewritten at or before it".
- **The window.** A finished task's page has a Proof card. It shows the data class note before anything else. "Export proof…" sends `run_export_choose` with the run id only. The shell shows the Windows folder dialog (`Pick::ProofFolder`) and sends `run.export` with the folder chosen. The answer reaches the WebView with the new folder's own name.
- **The package.** `ci/package.sh` builds `delego-verify` in release and adds it as Tauri's second external binary. Its checks now count three installed files, with `delego-verify.exe` among them. It checks the verifier for test-support strings like the other two executables, and leaves a copy beside the installer. `ci/package-install-test.ps1` expects the three files and runs the installed verifier on a folder that is not a bundle (exit code 1).

**Tests.**
- `crates/delego-bundle/tests/verify.rs` (22 since the reviews, all `q21_bundle_*`, so `ci/check-gate-tests.sh` guards them) on a synthetic bundle with a run stream (one payload deleted, one artifact recorded by its receipt) and a plan stream (another step's note left out):
  - it is written and verifies;
  - each change is reported at its first broken item: an event changed, deleted, inserted, moved, out of global order or renumbered; events cut off; the manifest's head; a payload changed, missing or present though absent; an artifact changed, missing, or replaced together with its manifest entry; an added file; a missing manifest or events file;
  - nothing that would not verify is written;
  - `q21_bundle_the_verifier_runs_from_another_folder_with_no_data_folder` runs `delego-verify.exe` with a cleared environment from an empty folder (exit codes 0, 1 and 2).
- **Mutation check.** Each rule of `verify` was replaced in turn by `if false {`, and at least one test failed for each. The first round found the global order untested; its test was added.
- `crates/delego-ledger/tests/export.rs` (6 since the review):
  - a step's export holds its stream and its plan's, without another task's notes;
  - a payload deleted under retention is listed with its tombstone;
  - another workspace's run is not exported;
  - a payload lost without a tombstone makes no export;
  - the exported data class is the run's own.
- `crates/delego-ledger/tests/event_chain.rs`: `q21_a_head_kept_elsewhere_reveals_the_newest_events_cut_off`.
- `apps/engine/tests/bundle.rs` (6, through `ctl`):
  - `q21_bundle_an_untouched_bundle_verifies_on_its_own_anywhere`: copied to another folder, Core stopped, the data folder removed. The output's bytes are the ones the run wrote, and the class note came before anything was written.
  - `q21_bundle_each_change_is_reported_at_its_first_broken_item`: on a real export. `events verify --head` refuses a bundle that does not verify.
  - `q21_bundle_exported_before_a_retention_sweep_still_verifies_after_it`: after the sweep at 91 days, the old bundle is unchanged, verifies, and its head passes `--head`. A new export lists the deleted payloads and has the same head.
  - `q21_bundle_a_head_reveals_the_newest_events_cut_off_in_the_database`.
  - `q21_bundle_a_plan_steps_bundle_holds_its_plan_run_without_another_steps_notes`: a two-step plan whose steps each post a note.
  - `an_export_goes_only_into_a_folder_outside_the_data_folder_for_a_run_of_this_workspace`.
- **Window and shell.**
  - The shell's unit test and Q8 (`q08_a_document_or_skill_comes_only_from_the_shells_own_dialog`, `q08_a_well_formed_call_reaches_core_as_exactly_one_message_of_its_kind`): the WebView names the run only, the folder comes from the dialog, the answer names the folder by its own name, and nothing reaches Core when no folder is chosen.
  - `apps/desktop/src/proof.test.tsx` (4).
  - `tests/architecture/tests/package.rs`: the two external binaries.
- **`bash ci/package.sh`**, run on 9 Dec 2026, passed. The rendered installer script copies `delego-desktop.exe`, `delego-engine.exe` and `delego-verify.exe`, and its uninstaller deletes all three. No executable holds a test-support string. The copy beside the installer prints its usage and exits with 2.
- **Not run:** `ci/package-install-test.ps1`, which installs on this computer and runs only with Silviu's yes. It runs again at the gate's walkthrough (T7.15).

**Review.** An independent reviewer, an agent started without this work's context, reviewed the working tree against 776e06b following `docs/review/security-review.md`, with the ledger's export and head check, the chain moved to `delego-domain`, the verifier and Core's export as its focus. It found the chain's hashing, the one read transaction, the content lock, the refusal of a folder inside the data folder and the WebView's paths to hold; no critical finding. Its two medium, four low and two note findings, each verified:
1. **Medium: a bundle changed only in its manifest still verified.** The manifest's list of absent payloads, its outputs, and the run's status and data class were tied to nothing in the chain: a result could be said deleted and taken out, an output added or taken out with its entry, a failed run said to have succeeded. Fixed, so the manifest says only what the chain ties down (`docs/bundle.md`, steps 4 to 7):
   - a payload may be absent only as retention deletes it (`operation.succeeded`, `run.waiting`, `run.input_provided`, a plan's `plan.note_posted`), after its event and under a rule, or as another step's note or move in the plan run's stream;
   - the run's status is the end its stream records, and none when it records none;
   - its data class is a known one, no lower than any context its chain records;
   - the outputs are exactly those the run's write receipts name, each with its receipt's SHA-256 (`delego_domain::outputs`, one definition for the ledger and the verifier), and the export takes them from the receipts, not from the outputs recorded as the run's. With Silviu's decision, retention keeps those receipts, so this holds after a sweep too.

   Tests: `q21_bundle_a_manifest_that_says_another_end_or_a_lower_class_is_reported`, `q21_bundle_a_payload_said_absent_that_cannot_be_is_reported`, `q21_bundle_an_output_no_receipt_names_or_one_a_receipt_names_missing_is_reported` (each change verified before the fix), the verifier's unit tests, `an_outputs_write_receipt_stays_when_the_runs_content_goes` (retention; failed before the fix: 4 receipts deleted, not 3) and `a_steps_export_names_every_output_it_wrote_and_leaves_out_another_tasks_moves` (export). `a_steps_export_holds_its_stream_and_its_plans_without_another_tasks_notes` now finds that an output recorded as the run's, with no receipt naming it, is not in the bundle.
2. **Medium: a run started by a rework, a retry or the coordinator again could not be exported**: the verifier wanted a plan payload naming the run with `step` and `task_id`, which `plan.step_reworked`, `plan.item_reworked`, `plan.coordinator_again` and `plan.items_retried` (its items) do not all have, so the export refused its own bundle. Fixed: the plan stream must hold an event of a start kind naming the run (for retried items, one of its items). Tests: `q21_bundle_a_run_started_by_a_rework_or_a_retry_verifies_with_another_steps_move_left_out`, one bundle per start kind, and `only_a_start_kind_naming_the_run_starts_it`, where a note or a move naming the run starts nothing.
3. **Low: a coordinator's move made by another task reached a step's bundle**, with its model's words (an item added, a stop's reason), perhaps of a higher class. Fixed with Silviu's decision: left out, as another step's note is. Tests: the export test above and `another_tasks_notes_and_moves_are_left_out_and_the_runs_own_kept`.
4. **Low: an export's refusal could carry a path to the window**: the chosen folder in Core's refusal, and full paths (the data folder's content store among them) in `delego_bundle::write`'s I/O errors. Fixed: Core's refusals name no folder and log it; `write` names files only within the bundle, or the output by its id. Tests: `a_refused_folder_is_not_named_in_the_refusal`, and the bundle tests' messages.
5. **Low: the folder dialog did not say which task's content or at which class.** Fixed: the shell asks Core for the run's class (`run.get`) and the dialog's title names it (`Pick::ProofFolder(ProofClass)`); a class it does not know is "unknown". Tests: Q8 (the dialog shown with CONFIDENTIAL, `run.get` before it, only `run.get` when no folder is chosen) and `a_proofs_dialog_names_a_known_class_or_unknown`.
6. **Low: `delego-verify` printed what a bundle says as it is**, so a manifest could send escape sequences to the terminal. Fixed: control characters but a line break are shown as `\u{..}`. Tests: `control_characters_are_shown_not_sent_to_the_terminal`, and the executable run on a manifest whose `format` holds escape sequences.
7. **Note: a rename that failed left the `.partial-` folder.** Fixed: it is removed. Test: `a_bundle_that_cannot_be_renamed_is_removed`.
8. **Note: an export written but not recorded was answered as done.** Fixed: the bundle is removed and the export refused, so no proof exists that the record does not name. Test: `a_proof_that_cannot_be_recorded_is_removed`.

**Second independent review** (10 Dec 2026). Another agent, started without this work's context, reviewed the fixes above following `docs/review/security-review.md`. It found no critical finding. Its one important and four minor findings, each verified:
1. **Important: an output could still be taken out with its receipt.** A bundle whose output's write receipt was said deleted under retention, with the output and its entry removed, verified: `operation.succeeded` may be absent, and an absent payload cannot be read to see that it was a write's. Fixed in both places:
   - retention keeps a receipt only for an operation proposed for `artifact.write` whose receipt names the output exactly as its row records it (path, version, media type, SHA-256); any other receipt is content, whatever its shape;
   - the verifier finds each result's operation from the attempt before it (`operation.dispatching`, `attempt.started` or `operation.unknown`, whose payloads retention never deletes; a run carries one operation at a time), and refuses a bundle that says a write's result was deleted.

   Tests: `q21_bundle_a_write_receipt_said_deleted_is_reported` (a read's result deleted verifies, the write's does not) and `an_outputs_write_receipt_stays_when_the_runs_content_goes` (now 7 of 8 deleted: another tool's look-alike, another path, version, media type, SHA-256 or output, and an output read back with its text).
2. **Minor: a plan step's bundle with its plan stream removed whole verifies**, as a task on its own: the run's chain does not name its plan run. Recorded as a limit, not fixed (`docs/bundle.md`, "What a bundle does not prove"). Naming the plan run in the run's own chain would change `run.created` for every run; it can be proposed if Silviu wants it.
3. **Minor: a status that only looks like the chain's could pass**, and a status other than an end was not checked. Fixed: `run.status` must be the status the stream's last status event leaves the run in (every change of a run's status appends one), and `delego-verify` shows invisible formatting characters as `\u{..}` too. Tests: `q21_bundle_a_manifest_that_says_another_end_or_a_lower_class_is_reported` (a look-alike `SUCCEEDED`, `ACTIVE` for a queued run), the executable on a look-alike status, and `control_characters_are_shown_not_sent_to_the_terminal`.
4. **Minor: an output's path, version and media type in the manifest were tied to nothing.** Fixed: the verifier compares the whole entry with its receipt (`WrittenOutput` holds every field). Test: `q21_bundle_an_outputs_entry_that_says_other_than_its_receipt_is_reported`.
5. **Minor: a row of spaces in `delego-verify`'s summary line**, from a lost line continuation. Fixed.

   Its notes, done: `starts` accepts items only for `plan.items_retried`, as `docs/bundle.md` says (the unit test checks it); step 7 names the non-empty fields and the two-receipt rule; `docs/bundle.md` says that a stop between the rename and the record leaves an unrecorded bundle. And the check-all run after the first review's fixes found two exports of one run in the same second refused, the second's name being taken (`q21_bundle_exported_before_a_retention_sweep_still_verifies_after_it` with failpoints): a taken name now gets `-2` to `-9`. Test: `q21_bundle_a_name_taken_gets_the_next_free_one`.

**Not covered here.**
- A plan step's bundle with its plan stream removed whole verifies as a task's on its own (second review, finding 2).
- The run's exact data class is not in its chain, so a bundle that verifies shows a class no lower than its contexts', not the pinned one (`docs/bundle.md`, "What a bundle proves").
- Why a payload is absent is the manifest's word: the verifier checks that it could be, not that it was (the same section).
- An output recorded as the run's whose write was cut off before its receipt is not in its bundle, which proves only what the chain records.

## T7.11 — Diagnostics

- **Settings → Engine** shows:
  - Core and its worker: running, since when, their versions;
  - the database: schema version, size, and "Check the database" (`PRAGMA integrity_check`, on request);
  - the content store: files whose bytes are missing or changed, from reconciliation;
  - backups and the last retention sweep;
  - the logs folder and its size.
- **"Save diagnostics…"** writes one file through the save dialog. It holds the facts above, plus error kinds and counts from the last 7 days.
  - It never holds raw log lines, keys, tokens, document content, payloads or model text.
- **`ctl diagnostics [--to <file>]`**.
- **Tests first:**
  - with a known test credential, a confidential document and a model answer in the data folder, the diagnostics file holds none of them;
  - "Check the database" reports a database corrupted on purpose.

Done when: the tests pass and the window test opens Settings → Engine.

**Status (10 Dec 2026).** Done, as `architecture.md` §15 ("Diagnostics (M7 T7.11)") and `ux.md` §4.9 describe. In short:
- **Core** answers `diagnostics.get` and `database.check` on a blocking thread, for any client (`apps/engine/src/diagnostics.rs`). It keeps:
  - when it started;
  - the worker's connection, with the version the worker now gives in `worker.hello`, forgotten as soon as the worker's process ends;
  - how many times it started the worker;
  - what start-up reconciliation found damaged;
  - the last database check.
- **The file** is made by `delego_client::diagnostics` for both `ctl diagnostics --to <file>` and the shell's "Save diagnostics…". The shell asks Core, shows the Windows save dialog and writes the file itself.
- **Error kinds** name Delego's own messages only from `KNOWN_MESSAGES`, which `tests/architecture` keeps exactly the fixed messages of Delego's `warn!` and `error!` calls. All 63 were already fixed words.
- **A part that cannot be read** is left out, and the rest is answered.
- **Tests.**
  - `apps/engine/tests/diagnostics.rs` (4): none of a test token, a CONFIDENTIAL document, a model answer or the data folder's path is in the file, though their words are planted in log lines; a stored file deleted while Core was stopped is named by the start of its hash; an index corrupted on purpose (its definition changed through `writable_schema`) makes "Check the database" report problems naming it, and exit 1; a worker stopped as a crash would stop it is started again, and the diagnostics say since when and count both starts.
  - The engine module's unit tests (3), `delego-client`'s (2).
  - The Q8 test `q08_diagnostics_are_saved_only_where_the_shells_dialog_says`.
  - The architecture rule and its unit tests (3).
  - `apps/desktop/src/diagnostics.test.tsx` (3).
  - The window test `t711_settings_shows_the_diagnostics_checks_the_database_and_saves_them` opens Settings → Engine, checks the database and saves the file through the Windows save dialog.
- **Review.** No security-critical crate was changed (`delego-policy`, the `delego-tools` dispatcher, `delego-ledger`, `delego-win`, `delego-package`), so no independent review is required.

## T7.12 — Notifications and the tray icon

- **A tray icon.** It shows how many things wait for the person, and offers Open and Quit. Closing the window can leave Delego in the tray (a setting).
- **A Windows notification** when an approval, a question or a plan step starts waiting for the person. Clicking it opens the window at that item.
- **The notification's words** are Delego's own sentence, plus names the person gave (an account's, an agent's, a plan's). It never carries text a model wrote. A notification is outside the WebView and its rendering rules, so model text could pass for Delego there.
- **Settings → Notifications:** pop up, quietly (tray count only), off (`ux.md` §4.9).
- **Start with Windows**, off unless the person turns it on, so routines fire after a restart.
- **Built in the shell's Rust side.** The WebView gets no new permission.
  - Tauri's tray support is a feature of the existing `tauri` crate.
  - A notification uses the Windows API through `delego-win` (reviewed) or a plugin. Each is checked in its documentation and `docs/dependencies.md` first.
- **Tests first:**
  - the notification text builder: no model text in any case, model text in a step's note or a question included;
  - the window test: an approval makes the tray count 1, and answering it makes it 0.

Done when: the tests pass, the UI suite passes 20 consecutive runs, and `ux.md` §9's row says it is done.

**Status (10 Dec 2026).** Done, as `architecture.md` §5.1 ("The tray icon and notifications (M7 T7.12)"), `security.md` §7 and `ux.md` §4.9 describe. Silviu's decisions (10 Dec 2026): closing the window leaves Delego in the tray by default; "Quit" in the tray icon's menu ends the window and the icon, and Core goes on; notifications pop up by default. In short:
- **The shell** (`apps/desktop/src-tauri/src/lib.rs`):
  - one desktop per data folder, through a named event;
  - Tauri's tray icon, with the count as its tooltip, "Open Delego" and "Quit";
  - closing to the tray;
  - a watcher every 5 s that shows a Windows notification for what starts waiting and withdraws it when it stops;
  - `--in-tray` for starting with Windows.
- **The logic** is in `delego_client::notices`, outside the Tauri crate so that it is tested without a window: what waits, the notifications' words, the tray's text, the settings file, the three commands, the Run key's command.
- **`delego-win`** gained three modules behind a new `tray` feature, which only the desktop enables:
  - `instance` (the named event);
  - `startup` (the Run key's value);
  - `toast` (WinRT notifications, as text nodes).
- **Dependencies.** No new crate: features of `windows` and `windows-sys` already in the graph, and Tauri's own `tray-icon` feature. The WebView gained only the three commands; Q8 covers them.
- **Notifications from a development build.** Microsoft documents that a desktop app needs its Start menu shortcut with its AppUserModelID; the installer gives it one (`local.delego.desktop`). On Silviu's computer a development build could show one too. So the window tests start the desktop with notifications set to quietly, and nothing reaches his notification centre.
- **The tray in the window test.** Windows 11 keeps a tray icon in the hidden icons, where UI Automation finds it only while that panel is open. So the window test reads the tray icon's text where Settings → Notifications shows it. Its tooltip was read once in the real tray ("Delego: no workspace yet", with `--in-tray` and no window shown); that is not a repeated test.
- **Tests.**
  - `delego_client::notices` (11): no notification carries model text in any case (a goal, a question, a step's note, an approval's subject, a plan named by an agent); names cleaned and cut; what waits; the tray's text; once per item; the settings file; the startup command whatever the folder's spelling.
  - `delego-win` (6): the second desktop signals the first and another folder's does not; an event made at Low integrity is refused; only this person's event at Medium or above counts; a NUL is refused; the Run value written, read and deleted under the test's own key; a notification's text is text, never markup.
  - Q8 (5): the settings are the shell's own and reach no Core; a refused change of starting with Windows is said and the settings kept; a clicked notification opens the window where it says; the watcher counts, notifies only what starts waiting and withdraws what a quit desktop left; starting with Windows changes only this desktop's value, under a test key.
  - `apps/desktop/src/notifications.test.tsx` (4).
  - The window test `t712_an_approval_counts_in_the_tray_closing_keeps_delego_and_a_second_start_brings_it_back`: the tray's count is 1 for an approval and 0 once it is answered; closing the window keeps Delego running; a second start on the same folder ends and brings the window back.
- **Review.** `delego-win` was changed, so an independent reviewer (an agent of the same tool, started without the author's context, following `docs/review/security-review.md`) reviewed the uncommitted change against `4fffb65`, with its callers. No critical or important finding; four minor ones, all real and fixed, each with a test that fails without the fix:
  1. **An event made first by another program** stopped the desktop from starting on that folder: a program at Low integrity may create names in the session. Now a desktop ends only for an event whose owner is this user and whose label is Medium or above (`instance.rs`). Otherwise it runs alone.
  2. **The Run key's command** broke for a data folder ending in `\` (the closing quote was read as part of the path, and `--in-tray` was lost) and for a relative folder. Now each path is made absolute and quoted as Windows programs read their arguments; the event's name also uses the absolute path.
  3. **Notifications of a desktop that quit or crashed** stayed in the notification centre after their items stopped waiting. Now the first look withdraws Delego's notifications, except those of what still waits (`withdraw_toasts_except`). This is tested through the shell's watcher with a fake; the call to Windows itself is not run in tests, because it would act on the person's notification centre.
  4. **Turning on** silently replaced another data folder's value, and "off deletes only this desktop's value" had no test. Now the window says when it replaced another's, and the rule is tested with the real registry calls under a test key.
  - **Not changed:** the reviewer's suggestion that a second desktop say something when it ends. Ending quietly once the first window is forward is the intended behaviour, and since finding 1 no other program can cause it.
  - The fixes were not reviewed again.

**Checks.** `ci/check-all.sh`: every check passed. `ci/ui-suite.sh 20`: 20 consecutive runs passed, each with all 22 window tests, `t712_an_approval_counts_in_the_tray_closing_keeps_delego_and_a_second_start_brings_it_back` among them.
- **One failure before that, cause not found.** A first `ci/ui-suite.sh 20` stopped in its sixth run: `t510_a_weekly_routine_is_made_and_enabled_in_the_window_and_runs_on_the_inbox_new_file` found nothing in the main window for 60 s, not even its title. Core's logs and Windows' application log showed nothing. The test then passed 10 times alone and in all 20 runs above.
- **What a repeat will tell.** The window tests now say, when they fail, whether the desktop still runs, whether it responds, which of its windows Windows calls its main window, every window it has, and the end of its own error output (`tests/integration/main.rs`, `Desktop::diagnosis`). One suspect is that last choice: the window runtime keeps a visible helper window of its own, which Windows may name the main window instead of Delego's.
- **Silviu's decision (10 Dec 2026):** commit with this failure recorded, and find its cause if it comes back.

**Follow-up: CI run 48635223076 failed.** (Reviewed with T7.13's change: no finding in the owner rule; one comment made exact, T7.13's finding 8.) `t712_the_second_desktop_on_a_folder_signals_the_first_and_another_folder_does_not` refused the event its own first claim had made: "made by another program". GitHub's Windows runner runs the tests as an elevated administrator, whose token makes the Administrators group, not the user, the owner of what it creates. A desktop started with "Run as administrator" would have been refused the same way and run a second time.
- **The fix.** A desktop counts an event whose owner is this user or the owner its own token gives what it creates (`current_default_owner_sid`), compared as a SID because SDDL writes the Administrators group as `BA`. Only an elevated administrator can make an object the Administrators group owns, so a desktop that does not run elevated still refuses one; a label below Medium is still refused.
- **Tests:** an event owned as this desktop's own objects counts and one owned by the Administrators group does not for a desktop that does not own as them; the event this process makes is owned by its token's default owner. The failure could not be reproduced on Silviu's computer, where Delego and the tests do not run elevated; the first test holds the case the runner met.

## T7.13 — The bounded relationship view (ADR-020)

- **"Related" on the page of a run, an artifact or a document** shows its neighbourhood. The relations are `architecture.md` §17's:
  - run used skill version;
  - run called tool version via connection;
  - run used provider and model;
  - run retrieved document version; run included document version;
  - artifact cites document version;
  - artifact generated by run;
  - routine triggered task;
  - plan run had step.
  "Retrieved", "included" and "cited" stay distinct.
- **Bounded.**
  - At most 2 steps away, and at most 50 items, with "more" when there are more.
  - Filtered by data class and workspace, as every list is.
- **A query over the relational records** (`relations.neighbourhood`), with no graph database. Its target is 200 ms for 2 steps on a database of 10,000 runs, measured in a test with generated data. If the target fails, it is reported before any other storage is considered (ADR-020).
- **A list grouped by relation**, readable by keyboard and screen reader. No drawn graph in M7.
- **Model-proposed relations** do not exist, so none is shown.
- **Tests first:**
  - each relation found from its records;
  - an item above the person's view filtered out;
  - the limit and "more";
  - the timing target;
  - the fast frontend test of the grouped list.

Done when: the tests pass and `architecture.md` §17 says what was built.

**Status (10 Dec 2026).** Done, as `architecture.md` §17 ("As built (M7 T7.13)") describes. In short:
- **The records.** A `relations` table (migration 0034) that Core reads from the event log, each event once, from a mark (`delego_ledger::relations`). Each relation comes from the record that states it: a run's pinned skill, model and plan step; a call Delego dispatched; the receipts of its own read tools; a context manifest's included tool results, which since this task name their operation's step; an output's row and stored bytes, among the passages its run read; a routine's firing. Core's code calls "cites" `REFERS_TO`, since core code holds no workload word (gate Q22).
- **The view.** `relations.neighbourhood` (`ctl relations show run|artifact|document <id>`; the shell's `relations_get`) gives at most 2 steps and 50 relations, the start's own first, with `more`. No end with secret data is returned or gone through, a secret start is refused, another workspace's records are never read. Core names each item: a document by its file name, an agent's words never as the person's.
- **The window.** "Related" on a task's page, under an output in Library → Reports and tables, and behind "Related" on each document's row: a list grouped by relation, in headings and lists (`Related.tsx`).
- **Retention.** A sweep reads every event into the relations first, and deletes a run's content only once every event of the run is read.
- **The target, measured.** Two steps on 10,000 generated runs (about 140,000 relations): 5.3 ms from a task, 1.7 ms from an output, 12.2 ms from a document, against 200 ms. No other storage is needed (ADR-020).
- **Tests.**
  - `cargo test -p delego-ledger --test relations` (12): each relation from its records; secret data and another workspace left out; 50 and more; each event once and the relations outliving the content; a race between two projections; a damaged payload; a run read through; only a dispatched call; only a passage the run read; many of one relation never pushing the others out; the timing.
  - `cargo test -p delego-engine --features dev-approvals,dev-fakes --test relations` (2): a W1 run's relations from the run, its output and its document through `ctl`; a secret run refused.
  - `t713_a_sweep_holds_back_a_run_the_relations_have_not_read_and_the_logs_still_go` in the engine's retention tests; `t713_a_tool_result_in_the_manifest_names_its_operations_step` in the runtime's; the shell's and Q8's `relations_get` tests; `src/related.test.tsx` (6).
- **Review.** `delego-ledger` changed, so an independent reviewer reviewed the working tree against 030d5ac on 10 Dec 2026: an agent that did not write the change, started with only the change, `docs/review/security-review.md` and the repository. It covered the T7.12 follow-up in `delego-win` too. No critical finding; 3 important and 5 minor. Each was verified against the code:
  1. *Important, fixed.* "Called tool" was read from proposals, so a call the policy denied, or one still waiting, appeared as called: the model chose it. Now only `operation.dispatching` states it. Test `t713_only_a_dispatched_call_is_a_tool_the_run_called`.
  2. *Important, fixed.* "Cites" counted any existing passage of the workspace an output named, read or not. Now only a passage the run's own read tools returned before the write counts, the acceptance check's rule. Test `t713_an_output_cites_only_passages_its_run_read_before_writing_it`. In two earlier tests an output cited a passage its run's search had not returned: the first now cites the passage its search returned, and the second's search returns the passage it cites, so each still checks what it checked.
  3. *Important, fixed.* A damaged payload failed every projection, and since a sweep that could not project deleted nothing, retention and the log sweep stopped for good. Now a payload that is not JSON states nothing, and a sweep holds back only the runs whose events are not read yet (`read_through`), deleting the others and the logs. Tests `t713_a_damaged_payload_states_nothing_and_the_projection_reads_on`, `t713_a_run_is_read_through_once_every_event_of_it_is_read`, `t713_a_sweep_holds_back_a_run_the_relations_have_not_read_and_the_logs_still_go` (failpoint `relations.projecting`).
  4. *Minor, documented.* Runs from before this build have no "included" relations; §17's limits say so.
  5. *Minor, fixed.* The start's own relations were the newest 51 each way, so many retrieved documents could push out the skill and the model. Now each relation is read on its own, through indexes that hold it. Test `t713_many_of_one_relation_never_push_out_the_starts_others`.
  6. *Minor, kept and documented.* An output whose bytes cannot be read cites nothing, and is not read again. Reading it again would let one failure that persists hold back every later event, which finding 3 removed; the log now says so.
  7. *Minor, fixed.* The tests named above, and `t713_a_batch_begun_from_a_mark_another_moved_records_nothing`, which runs a whole projection while another reads.
  8. *Minor, fixed.* `of_workspace` takes an enum; the invariant comment says why events commit in `gseq` order (`BEGIN IMMEDIATE`); `sid_to_string`'s SAFETY comment names all its callers' SIDs.

  Each fix's test was seen to fail with the fix undone. In the T7.12 follow-up the reviewer found the owner rule widens nothing for a desktop that does not run elevated: its token's default owner is the person.

## T7.14 — The clean-machine workflow (Q15, Q16, Q21 bundle)

- **`.github/workflows/clean-machine.yml`**, `workflow_dispatch` only, never on push.
- **Version N** is package 0.7.0 (T7.8). **Version N+1** is the package built from the gate's commit, with T7.9's migration. Both are signed locally with Delego's key; CI never holds it. How N reaches the runner is chosen by the minutes it costs: kept as a draft release asset of the private repository, or rebuilt from its tag.
- **Job 1** (a fresh runner):
  1. install N;
  2. make a run in its model call against a fake model server on 127.0.0.1 (a LOCAL provider), plus a pending approval;
  3. back up and export a run bundle, both uploaded as workflow artifacts;
  4. update to N+1 from its file;
  5. check that the runs resume and the approval is still pending for its digest, and that the migration ran behind a backup.
- **Job 2** (another fresh runner):
  1. install N;
  2. restore job 1's backup;
  3. check Q15's results, including the new segment for opaque state the runner's DPAPI cannot open, and the keys listed for re-entry;
  4. verify the bundle with the verifier alone, before installing anything.
- **Open until this task:** how a release build makes a pending approval on a clean runner. Release builds hold no test-support code and complete approvals in the native confirmation. The way is chosen from what release builds allow: the native confirmation driven through UI Automation, as `ci/ui-suite.sh` does, or a data folder prepared by the development build of the same version. If neither works, Silviu is asked before anything else is changed.
- **Its cost** is measured on its first run and recorded with the run's id.

Done when: one run of the workflow passes on the gate's commit.

**Status (11 Dec 2026).** Done: run 48764132473 of the workflow passed on 07b20cd, both jobs (below). Silviu's decisions (10 Dec 2026):
- **The pending approval on a clean runner** is made through the real window: a PowerShell script drives the installed release build through UI Automation and the native confirmation, as `ci/ui-suite.sh` does.
- **The packages reach the runners** as assets of a draft release of the private repository: N's package, N+1's signed package and N+1's `delego-verify.exe`. The workflow downloads them (`ci/clean-machine/assets.ps1`) and refuses an N whose SHA-256 is not T7.8's.
- **The gate's build is 0.7.1.**
- **Up to 4 manual runs** of this workflow, though Actions usage is over 50%, after a local rehearsal.

In short:
- **The workflow** (`.github/workflows/clean-machine.yml`): `workflow_dispatch` only, its actions pinned to full commits; `tests/architecture` refuses another trigger and an action not pinned (`t714_*`). Its token has `contents: write`, the only way a workflow's token reads a draft release; nothing in it writes.
- **The fake model** (`ci/clean-machine/fake-model.mjs`, Node only, on 127.0.0.1): speaks the first protocol family the window offers, answers the qualification's scenarios as a perfect model would, and three tasks by a marker in their goal. One of them gets opaque provider state with its first call, and its second call is held open while a file exists, so the task is in its model call during the backup and the update.
- **Job 1** (`ci/clean-machine/job-update.ps1`):
  - N's installer, taken out of its signed package (magic, size, SHA-256 checked), installed silently into a test folder;
  - its window: a new workspace from the welcome page, the provider and the account added and confirmed natively, their key and token stored as test values and removed at the end;
  - the model enabled and qualified (90 calls); a report task; its publication waiting for its approval; a task held in its model call;
  - a backup to a folder outside the data folder;
  - the update from N+1's package through Settings, the Windows open dialog and the native confirmation;
  - then checked: `update show` says `INSTALLED` from 0.7.0 to 0.7.1; `BEFORE_UPDATE` and `BEFORE_MIGRATION` backups exist; the approval waits for the same digest; the held task goes on and ends, its opaque state sent back on the same computer; every chain verifies; the window says which version runs and how the update ended;
  - N+1 exports the report task's bundle: version N has no export (T7.10 came after it).
- **Job 2** (`ci/clean-machine/job-restore.ps1`):
  - first the verifier alone, before anything is installed: the bundle verifies, and a copy with one byte changed is refused;
  - then N installed, job 1's backup restored into an empty folder, Core started;
  - then checked: every chain verifies; the artifact and the approval with its digest are there; the key and the token are listed `MISSING`; the held task waits for its provider, and once the key is entered again and the provider resumed, it ends `SUCCEEDED`, with one `model.segment_started` and no opaque state sent to the model;
  - only N's commands: N has no `database check` and no `run export`.
- **Rehearsed on Silviu's computer on 11 Dec 2026**, with his yes for the install. Both jobs passed:
  - job 1 installed 0.7.0 into `target\cm-rehearsal` and updated it to 0.7.1 through the window, started through Explorer, outside any job;
  - job 2 used N's own programs taken out of its installer, on the same computer (`-SameComputer`: there the sealed state opens, so the task goes on in the same segment).
  - Delego was uninstalled afterwards; no key, shortcut or registry entry was left.
- **What the rehearsal found:**
  - An empty data folder opens on the welcome page (T7.4): Core starts after "Start a new workspace".
  - The update's installer starts only from a desktop outside any job that forbids leaving it (T7.8, finding 6). A process the Task Scheduler starts is in such a job too, so a script that runs in a job starts the desktop through Explorer, as the Start menu does.
  - **An update puts the shortcuts back. Fixed in T7.15 (Silviu, 11 Dec 2026).** The shell starts the installer with `/S /R /ARGS`, without the template's `/UPDATE`. A silent install then makes the Start-menu and desktop shortcuts again, even ones the person removed. Nothing else changes: Start with Windows is untouched, as only the uninstaller removes it.
- **The runs:**
  - **Run 1** (48757389411, on d298dc0, about a minute): job 1 passed up to the update, its desktop started through Explorer as the runner's job forbids leaving it. Then it stopped: while the installer replaced `delego-engine.exe`, the script started `ctl` from the install folder, and Windows refused to start a file being written. Job 2 was skipped. Fixed: nothing is started from the install folder until the installer has started the new desktop (`.onInstSuccess`, once every file is in place), as a `ctl` started there could also hold the file and stop the install. A `ctl` that cannot start counts as no answer yet. Rehearsed again on Silviu's computer: job 1 passed.
  - **Run 2** (48764132473, on 07b20cd, run from the `wip` branch, which holds the same commit as `main`): both jobs passed.
    - Job 1 (85 s): 0.7.0 installed, its desktop started through Explorer, the provider and the account confirmed natively, the model qualified, the approval waiting, the task held in its model call, the backup; then the update to 0.7.1 through Settings: `INSTALLED` behind `BEFORE_UPDATE` and `BEFORE_MIGRATION`, the approval waiting for the same digest, the held task ended, three chains of 19, 13 and 22 events unbroken, the bundle exported by 0.7.1.
    - Job 2 (42 s), on another runner: the bundle verified with `delego-verify.exe` alone before anything was installed, and a copy with one byte changed was refused at the stream's first event. Then 0.7.0 installed, the backup restored (schema 32), the three chains unbroken, the approval with its digest, the key and the token `MISSING`; the held task waited for its provider, went on once its key was entered again and ended in a new model segment, its opaque state not sent.
- **Its cost.** Run 2: two jobs of 85 s and 42 s, 3 Windows minutes as each job is billed in whole minutes, about $0.03 of the month's $12 at `ci/actions-usage.sh`'s rate; the whole run took 136 s from its start. Run 1: 1 minute. GitHub's timing endpoint answers 0 ms for every job of this repository, so the time is the jobs' own start and end.
- **A flaky test found and fixed (Silviu, 11 Dec 2026: fix it now).** `ci/check-all.sh` before this status's commit failed once at T7.5's `q16_the_shell_says_why_the_core_it_started_did_not_start` (30 runs out of 30 passed alone, 20 out of 20 with its file). The cause was real: Core holds its pipe before it opens its database (T3.1), so the shell's link could connect and send its request, and when Core then refused a database from a newer Delego, the window said "Core closed the connection" instead of Core's reason. Now a failpoint (`core.pipe_held`, development builds) holds Core there, and `q16_the_shell_says_why_when_core_stopped_after_the_link_connected` makes the race every time: it failed with that message before the fix. The fix (`delego-client`'s link): when a request's connection breaks and the Core the link started less than 30 s ago ends within 5 s, other than because another Core holds the pipe, the error carries Core's reason; it stays a broken connection, so nothing treats the request as unsent.
- **The gate's commit.** The workflow passed on this task's commit. If T7.15 changes Delego's code, it runs once more on the gate's commit, with a new N+1 package signed from that commit; the draft release `m7-clean-machine` stays until then.

## T7.15 — Gate tests, suites, walkthrough

- **Gate tests by id.** `q15_*`, `q16_*` and `q21_bundle_*` are listed in `quality-gates.md`, so `ci/check-gate-tests.sh` protects them.
- **The suites, 20 consecutive runs each:** recovery, network and UI.
- **Authority unchanged.** The policy tests and Q4 to Q6 pass without a change. The milestone records each independent review.
- **The walkthrough** (`docs/review/M7-daily-use.md`), in plain words:
  - what was built and why;
  - how to back up, restore, update, export and verify;
  - what is kept and for how long;
  - what the notifications say.
- **The manual part of Q15 and Q16** on Silviu's computer, through computer use, in a test data folder and a test install location:
  - install, back up, restore, update;
  - a notification seen;
  - a bundle verified.
- **Then Silviu is asked** whether to install Delego for his daily use. That install would migrate his real data folder behind a backup.

Done when: the gate passes.

**Status (11 Dec 2026).** Done, and with it M7's gate: Silviu confirmed the walkthrough on 11 Dec 2026. The gate's commit is fc52fae. He chose not to install Delego for his daily use yet; his data folder stays as 0.7.0 migrated it, until he decides. Silviu's decisions (11 Dec 2026): the flaky `q16_` test fixed in T7.14's last commit; an update keeps the shortcuts (`/UPDATE`, dce2442); the manual part after the suites, in a test install location; job 1 rehearsed again with its new step first; the notification-centre click documented now and proposed for M8 (`ideas.md` I-16); the watchlist fixed here.
- **The gate's runs, on fc52fae:** Windows CI run 48836232362 passed (gate protection, desktop, rust). The clean-machine run 48836608958 passed, both jobs (120 s and 68 s: 4 Windows minutes, about $0.04), with job 1's new shortcut step and N+1's package built and signed again from fc52fae (SHA-256 `e006edfb2d9a060f72b84c91ee442d49c88f5eedd797689b6391093df28a7947`; `delego-verify.exe` came out byte for byte as before); the draft release holds them, its notes updated. It was the third of the four manual runs allowed. Actions usage after both: since 2026-12-01: 896 Windows, 0 Linux, 0 other job minutes; $8.96 of $12.00 (74%).
- **Gate tests by id.** `quality-gates.md` names `q15_*` (20 tests) in the Q15 row, `q16_*` (20) in the Q16 row and `q21_bundle_*` (27) in the Q21 row. `ci/check-gate-tests.sh` refuses any `fn qNN_` removed or ignored between two commits.
- **The suites, 20 consecutive runs each, on dce2442** (`ci/ui-suite.sh`, `ci/recovery-suite.sh`, `ci/network-suite.sh`): UI, 22 tests a run, 13:11 to 14:45 UTC; recovery, 14:45 to 15:23 UTC; network, 15:23 to 15:38 UTC. The watchlist's fix came after them; its fast tests, check-all's run of every window test and the gate's CI cover it.
- **Authority unchanged.** Nothing in `crates/delego-policy` or `tests/security` changed since M6's gate; Q4 to Q6 (`tests/security/m4.rs`) pass in every check-all. The independent reviews of M7's changes to `delego-ledger`, the dispatcher, `delego-win` and `delego-package` are recorded with their tasks: T7.2 (three), T7.7, T7.8 (with its `delego-ledger` change), T7.9, T7.10 (two), T7.12 (its CI fix reviewed with T7.13) and T7.13. T7.3 to T7.6, T7.11, T7.14 and T7.15 changed none of them, each saying so.
- **Job 1 rehearsed again** on Silviu's computer with its new step (an update with `/UPDATE` keeps the shortcuts as the person left them): it passed, after one fix found by its first try: Windows PowerShell's `Start-Process -Wait` also waits for every process the installer starts, and the installer starts Delego again, so the step now waits for the installer's own process.
- **The manual part of Q15 and Q16** (11 Dec 2026, 17:30 to 17:40), on Silviu's computer, through computer use and the scripts of `target/m7-manual` (not committed):
  - **First, an incident.** The installer of 0.7.0 was first started as a wizard, through Explorer. Computer use could not see its window, and within 25 s the wizard was completed with its defaults (not by the agent, which had no access to it): Delego installed into `%LOCALAPPDATA%\Programs\Delego`, with its shortcuts, and its finish page's "Run Delego" started it on Silviu's real data folder. Its Core migrated that folder from schema 17 to 32, behind a backup made first (`before-migration`), made the day's backup, and ran no task and called no model; the agent stopped it after two minutes. Silviu chose to uninstall it (done: nothing left but the data folder) and to keep the data folder migrated. From then on, test installs are silent (`/S /D=<test folder>`), never the wizard.
  - **Installed.** 0.7.0's own installer, silent, into `target\m7-manual\install`. A script gave it a workspace through its window: the fake model's provider and an account, each confirmed natively, and a task that wrote a report.
  - **Backed up.** Settings → Engine → "Back up to…", the folder chosen in the Windows dialog: "3 files, 669.0 KB. It verifies."
  - **Restored.** A second window on an empty test folder opened on the welcome page; "Restore from a backup…" with that backup's folder: "2 files, 668.1 KB, 2 histories checked" (the manifest is not copied). Through `ctl`: the same task, SUCCEEDED, its 19 events unbroken, both keys STORED.
  - **Updated.** Settings → "Install an update from a file…", the package chosen in the Windows open dialog, the native confirmation with the installer's size and SHA-256 (`e7d11db2…`, the package signed that afternoon): 0.7.1 ran on the same folder within seconds; `update show`: INSTALLED from 0.7.0 to 0.7.1, behind its backup.
  - **A notification seen.** The window closed to the tray; a publication waiting for an approval made "An approval waits for you" in the Windows notification centre (Do not disturb is on there, so nothing popped up). The tray icon's tooltip said "Delego: 1 item waits for you", and a click on it opened the window with the approval under "Needs you".
  - **A bundle verified.** "Export proof…", the folder chosen in the Windows dialog: "19 events, 17 contents kept; 1 output. It verifies." The installed `delego-verify.exe` verified a copy in another folder, and refused it with one byte of its output changed, naming that output.
  - **Cleaned up.** Uninstalled; no uninstall entry, Run value, shortcut or process left; the test key and token deleted; the real `delego.db` untouched since the incident.
- **What the manual part found:**
  1. **The watchlist kept saying Core was not reachable** after a new workspace or a restore, until the window started again: it read Core's list once, and its first read on a folder with no workspace fails. It is read again now once Core answers (`apps/desktop/src/watchlist.test.tsx`, failing before the fix).
  2. **A notification clicked in the notification centre** is removed and opens nothing: Windows passes such clicks to a desktop app only through a COM activator, which Delego does not have. Documented in `architecture.md`, `ux.md` and the walkthrough; the activator is `ideas.md` I-16, for M8.
  3. **`Remove-TestCredential` did nothing in a process that had not written the credential** (`ci/clean-machine/common.ps1`); the manual part's clean-up left the two test credentials, deleted afterwards. It loads its calls itself now; checked with a credential written by one process and deleted by another.

---

## Not in M7

- **Authenticode signing.** Before a public release (ADR-025, ADR-026).
- **Looking for updates on the internet** (ADR-030). Once a public place to publish them exists.
- **Compaction of long runs** (external audit F5). Its own ADR, when a workload meets it.
- **Prices and cost** (external audit §4). Usage is recorded; prices are not.
- **Answers streamed to the window** (external audit F9).
- **ADR-022 (OAuth), ADR-025 (licence), ADR-028 (local MCP containment).** Open or proposed, unchanged.
- **Encrypted backups.** Silviu chose plain backups (T7.0). Encryption can come back as an idea.
- **A drawn relationship graph**, and model-proposed relations.
- **`ideas.md` I-15** (organizational knowledge). Decided after M7's gate.

## Exit gate

- [x] Q15, Q16 and Q21 (bundle) pass on a clean Windows machine: the clean-machine workflow's run (T7.14).
- [x] The manual part of Q15 and Q16 is done on Silviu's computer, in a test data folder (T7.15).
- [x] Every earlier gate still passes: Windows CI on the gate's commit.
- [x] The recovery, network and UI suites pass 20 consecutive runs each.
- [x] `q15_*`, `q16_*` and `q21_bundle_*` are protected by `ci/check-gate-tests.sh`.
- [x] Each change to `delego-ledger`, the dispatcher, `delego-win` and the package check is reviewed independently, its findings fixed with tests and recorded here.
- [x] Every new dependency has its row, and `cargo deny check` and `cargo audit` pass.
- [x] Silviu confirms the walkthrough (11 Dec 2026).

Then M8 (expansion by evidence) is planned with what M7 taught us, and `ideas.md` I-15 is decided.
