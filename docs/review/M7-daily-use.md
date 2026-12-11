# M7 review walkthrough: daily use

For Silviu, as for M1 to M6. M6 showed that several agents can work together without gaining authority. M7 had to make Delego something you can live with every day: your work survives a broken computer, Delego can be installed and updated without losing anything, you can prove what a task did to someone who has no Delego, old content goes away on a rule you choose, and Delego tells you when something waits for you. Nothing in M7 gives an agent more authority: the policy and its tests did not change (§14).

This walkthrough says, in plain words and in the order you would meet them, what was built and why, how to use it, what is kept and for how long, and what the notifications say. Each part names where it is in the code and which tests prove it; `architecture.md` has the details ("As built (M7 …)"). Written on 11 December 2026.

What to read yourself, because they are the security-critical parts M7 touched (each was reviewed by an independent reviewer, and every finding is in the milestone): the update package check, [`check_package`](../../crates/delego-package/src/lib.rs) and [`extract_installer`](../../crates/delego-package/src/lib.rs); in `delego-win`, the one-desktop-per-folder event [`claim_instance`](../../crates/delego-win/src/instance.rs), the notifications [`show_toast`](../../crates/delego-win/src/toast.rs) and the Start-with-Windows value [`write_run_value`](../../crates/delego-win/src/startup.rs); in `delego-ledger`, retention's [`delete_run_content`](../../crates/delego-ledger/src/retention.rs), the bundle's [`run_export`](../../crates/delego-ledger/src/export.rs) and the relationship view's [`neighbourhood`](../../crates/delego-ledger/src/relations.rs).

---

## 1. The words

- **Data folder**: where Delego keeps your workspace: the database, documents, outputs, logs and backups. `%LOCALAPPDATA%\Delego` unless you start Delego with another. Keys and tokens are never in it: they stay in Windows Credential Manager.
- **Backup**: a folder holding one consistent copy of the database, every document and output it refers to, and a manifest with the SHA-256 of each file.
- **Restore**: making a new data folder from a backup.
- **Update package**: one file, `Delego_<version>.delego-package`, that holds the installer of a newer Delego and Delego's signature over it.
- **Proof** (a run bundle): a folder with a task's events and the outputs it wrote, which anyone can check with `delego-verify.exe` alone.
- **Retention**: how long a task's content is kept after it ends.
- **Tombstone**: what is left when content is deleted: its SHA-256, size and type, so the task's record still verifies.

---

## 2. What M7 added, at a glance

```text
backups        every day, before an update and a migration, "Back up now", "Back up to…"; checked   (§3)
restore        only into an empty folder; keys entered again; work goes on                            (§4)
migrations     an older database backed up first; a newer one refused, and the window says why        (§5)
install        one installer, for you only, never into a data folder                                    (§6)
updates        only from a file you bring, signed with Delego's key, after a backup                    (§7)
proof          "Export proof…" and delego-verify.exe, with nothing else of Delego                       (§8)
retention      a task's content 90 days after it ends (or 30, 365, never); logs 30 days                (§9)
notifications  the tray icon and Windows notifications, in Delego's own words                          (§10)
diagnostics    what someone who helps needs, never your content or a key                                (§11)
related        what a task, an output or a document is linked to, at most two steps away               (§12)
plans          W4's leftovers: names instead of ids, a plan changed into its next version               (§13)
clean Windows  the whole of it tried on GitHub's fresh Windows computers                                (§14)
```

---

## 3. Backups

**Why.** Until M7 a broken disk or a deleted folder lost everything. A backup must be a set that belongs together: a database copied at one instant, with exactly the files it refers to, while work goes on.

**When one is made.** Every day, by itself; before every update and before every migration; and when you ask: Settings → Engine → "Back up now", or "Back up to…" for a folder you choose (outside the data folder). From the command line: `ctl backup now [--to <folder>]`.

**What it holds.** `delego.db`, copied by SQLite at one instant while Core goes on working; the documents and outputs that copy refers to, each checked against its SHA-256 as it is copied; and `manifest.json`, written last. A backup cut off by a crash never looks complete. **It never holds a key or a token**: they are in Credential Manager, never in the data folder. Backups are not encrypted, as you decided (7 Dec 2026), like the database itself: a copy outside the data folder holds your documents in clear, and the window says so.

**Kept.** In `<data folder>\backups`, the newest 7 daily or requested backups, and apart from them the newest 3 made before an update or a migration. A backup in a folder you chose is never removed by Delego.

**Checked.** Every backup is checked when it is made, and again with "Verify" (`ctl backup verify <folder>`): a file missing, changed or added is reported.

Code: `apps/engine/src/backup.rs`. Tests: `apps/engine/tests/backup.rs` (`q15_*`: a backup made while a task is in its model call and an approval waits, no secret in it, a changed file found, cut off by a crash, 7 kept), and the recovery suite's `q15_core_killed_during_a_backup_leaves_no_complete_backup_and_the_work_recovers`.

---

## 4. Restore

**Why.** A backup is only worth something if it can be restored, also on another computer.

**How.** Start Delego on an empty data folder: it opens on a welcome page with "Start a new workspace" and "Restore from a backup…". Choose the backup's folder in the Windows dialog. Or from the command line: `delego-engine --role restore --data-dir <empty folder> --from <backup folder>`.

**What it does.**
- It restores **only into an empty folder**, so it never replaces or mixes your work.
- It checks the whole backup before it copies anything: a backup with one changed byte is refused.
- It copies, checks every event chain again, and only then makes the database the folder's.
- Core then starts as after a crash: a task that was in its model call makes that call again, an approval that waited still waits **for the same action, exactly**, an action whose result was unknown is reconciled, never made twice.

**Keys and tokens are entered again.** They did not travel with the backup. Settings → Keys and tokens (`ctl key list`) shows each as stored or missing, never its value; a task whose provider's key is missing waits, and goes on by itself once you enter it.

**On another computer.** A model's sealed state (`model-gateway.md` §7) is protected by Windows for your account on the computer that made it, and cannot be opened elsewhere. A task that had such state goes on in a **new model segment**, without it, instead of failing; its page says so.

Code: `apps/engine/src/restore.rs`. Tests: `apps/engine/tests/restore.rs` (`q15_*`), `apps/engine/tests/providers.rs`, `crates/delego-runtime/tests/engine.rs`, and, on two fresh Windows computers, the clean-machine workflow (§14).

---

## 5. Migrations behind a backup

**Why.** A newer Delego may change the database's layout. If that change failed halfway, your data could be left in a state neither version reads.

**What happens.** Before Core migrates a database an older Delego left, it makes a backup of the kind "before a migration". If that backup fails, nothing is migrated and Core does not start. A database from a **newer** Delego is refused: Core does not touch it. In both cases the window says why at once, in Core's own words, under "Engine not connected", instead of only "not connected". (A rare race in that message was found and fixed during T7.14: the window now says Core's reason also when it reached Core just before Core stopped.)

Code: `apps/engine/src/migration.rs`, the shell's link in `crates/delego-client/src/link.rs`. Tests: `apps/engine/tests/migration.rs` (`q16_*`), `apps/engine/tests/link.rs` (`q16_*`), and the recovery suite's `q16_*`.

---

## 6. Installing

One installer, `Delego_<version>_x64-setup.exe`, for you only (no administrator), into `%LOCALAPPDATA%\Programs\Delego`. It installs the desktop, the engine beside it and `delego-verify.exe`. It **refuses to install into a data folder**, and uninstalling never touches your data folder. It is Tauri's installer script with one line changed (where it installs), and a test checks that the rest is Tauri's file byte for byte.

Built by `bash ci/package.sh`. Tests: `tests/architecture/tests/package.rs`, and `ci/package-install-test.ps1`, which installs into a test folder, starts it on a test data folder and uninstalls (run on your computer only with your yes).

---

## 7. Updates

**Why only from a file.** Delego does not look for updates on the internet (ADR-030): there is no public place to publish them yet. You bring the file.

**How.** Settings → Engine → Updates → "Install an update from a file…", choose the `.delego-package` in the Windows dialog, read the native confirmation, confirm.

**What protects you.**
- **The signature.** Delego believes nothing in the package before its signature verifies with Delego's release key, whose public half is built into Delego. The key itself is only in Credential Manager on your computer (`delego/signing/release`) and never leaves it. Then the package must be Delego, **newer** than the running version, and its installer must be exactly the size and SHA-256 the signed manifest says. A package that fails any of these is refused with the reason, and nothing is left behind.
- **The native confirmation** shows what Delego read in the signed manifest (never the file's name): the running and the new version, the installer's size and SHA-256, and what happens next.
- **A backup first.** Core stops its work, makes a backup "before an update", then stops. The desktop checks the installer once more, starts it and closes. The new version starts on the same data folder, migrates behind its own backup, and goes on with the work: tasks continue, approvals still wait for the same action.
- **Your shortcuts stay as you left them** (T7.15, your choice of 11 Dec 2026): the desktop starts the installer in its update mode, so a Start-menu or desktop shortcut you removed is not made again. Updates started by 0.7.0 still make them again, as 0.7.0 predates this.
- **How it ended** is recorded at the next start and shown in Settings: installed, not installed (nothing lost, the backup is kept), not started, or restored.

Code: `crates/delego-package` (the check), `apps/engine/src/update.rs`, `crates/delego-client/src/shell.rs` (`installer_arguments`). Signing: `bash ci/sign-package.sh`, which uses `tools/package-signer`. Tests: `crates/delego-package` (another key, a changed byte, not newer, another product refused), `apps/engine/tests/update.rs` (`q16_*`), the recovery suite's `q16_an_update_to_a_newer_build_…`, and the clean-machine workflow (§14).

---

## 8. Proof of what a task did

**Why.** "Delego says so" is not proof for someone who has no Delego. A proof must be checkable with nothing of Delego but one small program, or by hand.

**How.** On a task's page, "Export proof…", then choose a folder outside the data folder (the dialog's title names the task's data class). From the command line: `ctl run export <run> <folder>`. To check it, anywhere: `delego-verify.exe <folder>`. It prints "The bundle verifies." with what the proof holds, or the first thing that does not verify and exits with 1. `docs/bundle.md` explains how to check one by hand with any SHA-256 tool.

**What it proves.** That the events are the task's chain, unbroken from its first event to the head the proof records; that each output is exactly the bytes the task's write receipt names; that every output a receipt names is there; and that the task's status is the one its last event left. `ctl events verify <run> --head <proof>` also shows whether events were cut off from the database since the proof was made.

**Its limit**, written in `docs/bundle.md`: a proof of a plan's step from which the plan's own events were removed whole still verifies, as the proof of an independent task.

Code: `crates/delego-bundle`, `crates/delego-ledger/src/export.rs`. Tests: `crates/delego-bundle/tests/verify.rs` and `apps/engine/tests/bundle.rs` (`q21_bundle_*`).

---

## 9. What is kept, and for how long

**A task's content** is deleted **90 days after the task ends** (your decision of 7 Dec 2026); in Settings → Engine → Retention you can choose 30 days, a year or never (`ctl retention set`). A task's content is: what the model answered, what a tool returned, the agent's questions and your answers. A plan's notes go the same way once the plan and all its steps have ended.

**Kept, always:** the task and all its events; your decisions and approvals; the receipts of actions outside the computer (such as W2's publication) and of each output written; the outputs, documents and sources; the memory you kept. Where content was deleted, a tombstone keeps its SHA-256, so the task's chain still verifies and its page says when and under which rule its content was deleted. Deleted words are overwritten in the database file, not left in free space.

**Never deleted early:** a task that has not ended, a step of a plan still going, or anything a backup is copying at that moment. A shorter rule deletes at the next daily sweep, never at once.

**Logs**: 30 days, whatever the rule. **Backups**: §3.

Code: `apps/engine/src/retention.rs`, `crates/delego-ledger/src/retention.rs`. Tests: `apps/engine/tests/retention.rs` and `crates/delego-ledger/tests/retention.rs` (91 days gone, 89 kept, a running task never swept, a backup waited for, never, a sweep cut off).

---

## 10. Notifications and the tray icon

**Why.** A task that waits for your approval or your answer is useless if you do not know it waits.

**The tray icon** says how many things wait for you ("Delego: 1 item waits for you", "Delego: nothing waits for you", or "Delego: the engine is not connected"). Its menu has "Open Delego" and "Quit". Closing the window keeps Delego in the tray (your choice, 10 Dec 2026); Quit ends the window and the icon, while the engine goes on.

**A notification** pops up once when something starts waiting, never while Delego's window is the active one, and is withdrawn when it no longer waits. What it says, word for word:

- **An approval waits for you**: "A task asks for your approval before it acts. Open Delego to see exactly what it would do." When the action uses an account or a tool server, it adds "It would act through your account “name”." or "It would use your tool server “name”."
- **A question waits for you**: "A task asks you something before it goes on. Open Delego to answer it."
- **A plan waits for you**: "The plan “name” waits for your decision on a step. Open Delego to decide." A plan an agent proposed is not named: "A plan waits for your decision on a step."

These are Delego's own sentences. The only names in them are names **you** gave, cleaned of invisible characters and cut to 60 characters. **Never** a goal, a question, a note or anything a model could have written, so a notification cannot be used to trick you. Clicking one **as it pops up** opens the window at the item. **A limit found on your computer:** with Do not disturb on, Windows shows no pop-up, only the notification centre, and a click there removes Delego's notification without opening anything, because Windows passes those clicks to a desktop app only through a COM activator Delego does not have yet (your choice, 11 Dec 2026: documented now, the activator proposed for M8 as idea I-16). There, open Delego from the tray icon: its count says what waits.

**Settings → Notifications**: pop up (the default), quietly (only the tray's count) or off; and "Start with Windows" (off unless you turn it on), so routines fire after a restart. A second start of Delego on the same data folder brings the open window forward instead of starting another.

Code: `crates/delego-client/src/notices.rs`, `crates/delego-win/src/toast.rs`, `instance.rs`, `startup.rs`. Tests: the unit tests of `notices.rs` (the words, the cleaning, a model's text never shown) and, with the real window, `t712_*` in `tests/integration/main.rs`.

---

## 11. Diagnostics

Settings → Engine → Diagnostics shows what someone who helps you needs: the versions, since when Core and its worker run and how often the worker was started, the database's schema and size ("Check the database"), stored files found missing or changed, backups, retention, and the warnings and errors of the last 7 days, counted by kind. "Save diagnostics…" writes it to a file you choose (`ctl diagnostics --to <file>`).

**It never holds** a log line, a key, a token, a document, a task's content or a folder's path. A message is named only when it is one of Delego's own fixed messages; a test keeps that list exactly the messages in the code.

Code: `apps/engine/src/diagnostics.rs`. Tests: `apps/engine/tests/diagnostics.rs` (a test token, a confidential document, a model's answer and the folder's path put even into the logs, and none of them in the file).

---

## 12. Related

On a task's page, under an output in Library and on each document, "Related" lists what it is linked to, at most two steps away and at most 50 (with "more"): the skill, the tools, the model, the documents found, given to the model or cited, the outputs written, the routine and the plan. Each link comes from Delego's own records, never from what a model or a tool wrote; SECRET data and other workspaces never appear. On 10,000 tasks it answers in about 12 ms, so no graph database is needed.

Code: `crates/delego-ledger/src/relations.rs`. Tests: `crates/delego-ledger/tests/relations.rs`, `apps/engine/tests/relations.rs`.

---

## 13. Plans: what W4 live left (T7.2)

The approval card and the native confirmation now name an account by the name you gave it and each output by its path and version, not by ids. A plan can be changed in Workflows into its next version. The words you leave unchanged from an agent's proposal stay marked as the agent's (your decision, 7 Dec 2026), so you always know who wrote what.

---

## 14. On a clean Windows

The clean-machine workflow (`.github/workflows/clean-machine.yml`, run by hand only) does on GitHub's fresh Windows computers what you would do on a new computer:

- **Job 1** installs Delego 0.7.0 from its signed package and, through its real window and native confirmations, adds a provider for a fake model and an account, starts a task that waits for your approval and one held in its model call, and makes a backup. Then it updates to 0.7.1 from its signed package through Settings, and checks that the update ended "installed" behind its two backups, that the approval still waits for the same action, that the held task went on and ended, and that every chain verifies. 0.7.1 then exports a proof.
- **Job 2**, on another computer, first checks that proof with `delego-verify.exe` alone, before anything is installed, and that a copy with one changed byte is refused. Then it installs 0.7.0, restores job 1's backup, and checks the tasks, the approval, the keys listed as missing, and the held task going on in a new model segment once its key is entered again.

Run 48764132473 passed on 11 December 2026, in 3 Windows minutes. On the gate's commit (fc52fae), run 48836608958 passed too, in 4 Windows minutes, with one check more: a later update keeps the shortcuts as you left them.

---

## 15. Tried on your computer (11 December 2026)

Everything ran in test folders under `target\m7-manual`, with a fake model on your computer, never on your own data. What I saw, through computer use:

- **Installed** Delego 0.7.0 with its own installer (silently, into the test folder).
- **Backed up** with "Back up to…" and a folder chosen in the Windows dialog: "3 files, 669.0 KB. It verifies."
- **Restored** that backup into an empty test folder from the welcome page: the same task, its history unbroken, the keys still stored (same computer).
- **Updated** to 0.7.1 from Settings: the package chosen in the Windows dialog, the native confirmation showing the installer's size and SHA-256, then 0.7.1 running on the same folder within seconds, behind a backup.
- **A notification**: "An approval waits for you", in the Windows notification centre. The tray icon said "Delego: 1 item waits for you", and clicking it opened the approval.
- **A proof** exported with "Export proof…" and checked by `delego-verify.exe` in another folder; with one byte changed, it was refused and the changed output named.
- **Then** everything was uninstalled, and the test key and token deleted.

**What went wrong first.** The installer was first started as its usual wizard. I could not see that window, and within seconds it was completed with its defaults: Delego installed in the usual place and started on your real data folder, whose database it migrated (schema 17 to 32) after a backup it made first. I stopped it after two minutes; it ran no task and called no model. You chose to uninstall it and to keep the folder as migrated; the backup made before the migration stays in its `backups` folder. Test installs are silent from now on.

**What it found, besides:**
- The sidebar's watchlist kept saying "Core is not reachable" after a new workspace or a restore, until the window started again. Fixed: it reads Core again once Core answers.
- A click on Delego's notification **in the notification centre** removes it and opens nothing (section 10): documented, the fix proposed for M8.
- A test helper left the two test credentials behind; they were deleted and the helper fixed.

---

## 16. Authority: unchanged

- `delego-policy` and its tests did not change in M7, nor did the security tests Q4 to Q6; they pass as they were.
- Every change to `delego-ledger`, `delego-win` and `delego-package` was reviewed by an independent reviewer (an agent started without the author's context, following `docs/review/security-review.md`). Each finding was checked, and those that were real were fixed with a test that failed first; the milestone records each review.
- An update is completed only in the native confirmation, as approvals are (ADR-012). The files and folders M7 asks for (an update package, a backup to restore, a folder for a backup or a proof, the diagnostics file) are chosen in Windows' own dialogs: the window itself names no file and no folder.

---

## 17. Not in M7

Signing the installer with a certificate (Authenticode), looking for updates on the internet, encrypted backups, compaction of long tasks, prices, answers streamed to the window, a drawn relationship graph: each waits for its own decision (`docs/milestones/M7-daily-use-hardening.md`, "Not in M7").
