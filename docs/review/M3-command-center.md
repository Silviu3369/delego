# M3 review walkthrough: the command surface, the native confirmation and the event replay

For Silviu, as for M1 and M2. It explains in plain language, in the order things happen, how the desktop app's window asks for things without holding any authority, how an approval is completed only outside that window, how the window shows a run that it never stores, and how a key or a file reaches Delego without passing through the window. Every rule links to the code that enforces it and to the tests that prove it. Line numbers are those of 9 November 2026; the names stay valid if they move.

Read it with the code open. What to read yourself: `crates/delego-client/src/shell.rs` (every check between the window and Core), `apps/engine/src/approvals.rs` (Core's rule for approvals), `crates/delego-win/src/dialog.rs` and `prompt.rs` (the two native windows that matter most), and `apps/desktop/src-tauri/capabilities/default.json` (what the window may call at all).

---

## 1. The words

- **WebView**: the page you see in the Delego window, written in TypeScript and React (`apps/desktop/src`). Treated as if it could be compromised: it holds no authority (ADR-008). It asks; others decide.
- **Shell**: the Rust part of the desktop app (`apps/desktop/src-tauri`, built on Tauri). It owns the window, checks every request from the WebView, and shows the native windows.
- **Core**: the engine process (`delego-engine --role core`). It owns the database and decides; the shell talks to it over the named pipe, like `ctl`.
- **Command**: a named request the WebView may make to the shell (`task_submit`, `run_watch`, `approval_decide`, …). Each becomes at most one protocol message to Core.
- **Capability**: Tauri's list of what one window may call. Delego's lists exactly its own commands and nothing else.
- **Native window**: a window the shell shows outside the WebView, which the page cannot draw over or press: the approval confirmation (a Windows task dialog), the file dialog (the Windows Common Item Dialog) and the key prompt (the Windows credential prompt).
- **Digest**: the fingerprint of exactly what an approval allows (action, destination, payload, artifacts). An approval is valid only for its digest, once (M1).
- **gseq**: the global sequence number of an event in Core's database. A window that knows the last `gseq` it showed can ask for everything after it.

---

## 2. Three layers, each checking the one before

```text
WebView (the page)  --command-->  shell (Rust)  --one message-->  Core
   asks only                       checks, opens native windows    checks again, decides
```

Nothing the WebView sends reaches Core unchecked by the shell, and nothing the shell forwards is trusted by Core. Answers go back through the shell, which passes on only what the WebView may see.

---

## 3. The command surface: what the window may ask

**Only Delego's commands exist for the window.** The command list is [`COMMANDS`](../../crates/delego-client/src/shell.rs#L47) (and `apps/desktop/src-tauri/src/command_names.rs`). The build script declares it to Tauri ([`AppManifest::commands`](../../apps/desktop/src-tauri/build.rs#L7)), so Tauri generates an `allow-<command>` permission for each, and refuses any command no capability grants. The capability ([`default.json`](../../apps/desktop/src-tauri/capabilities/default.json)) grants exactly those permissions to the main window, for local content only: no Tauri core permission and no plugin, so the WebView has no filesystem, shell, HTTP, opener or event access.
Tests (`apps/desktop/src-tauri/tests/q08_command_surface.rs`, a simulated compromised frontend going through Tauri's real IPC handling):
- `q08_the_capability_grants_exactly_the_shell_commands_and_nothing_else` (line 505): the capability file equals the command list, permission for permission.
- `q08_unknown_commands_plugins_core_commands_remote_origins_and_other_windows_are_rejected` (line 548): unknown commands, plugin calls (`fs`, `shell`, `opener`, `http`, `dialog`, …), Core's path-taking commands (`document_add`, `skill_import`, `inbox_add`), requests from a remote origin and from another window are all refused.

**The shell checks every call before it reaches Core.** [`prepare`](../../crates/delego-client/src/shell.rs#L129): the command must be listed; its arguments must parse as that command's protocol body, with unknown fields and wrong types refused; ids, names and references are 1 to 256 printable ASCII characters ([`check_identifier`](../../crates/delego-client/src/shell.rs#L1100)), URLs at most 2,048 ([`check_url`](../../crates/delego-client/src/shell.rs#L1106)), a goal at most 8,000 characters without control characters other than line breaks and tabs ([`check_free_text`](../../crates/delego-client/src/shell.rs#L1126)); the message is at most 64 KiB. Commands that need a native window are never sent as they come (they return `dialog_command` from `prepare`).
Tests: `q08_every_command_rejects_hostile_input_before_it_reaches_core` (line 601: for every command, more than 200 hostile calls with missing or wrong-typed arguments, unknown fields, 300 KB values, NUL characters and oversized lists, and nothing reaches the fake Core) and `q08_a_well_formed_call_reaches_core_as_exactly_one_message_of_its_kind` (line 635).

**Only the expected answer comes back.** [`answer`](../../crates/delego-client/src/shell.rs#L380) passes on an answer only of the kind the command expects, or Core's typed error; anything else is a rejection. Before any answer or event reaches the WebView, [`for_webview`](../../crates/delego-client/src/shell.rs#L540) removes provider state sealed for this machine and replaces every file path by the file's name. Test: `q08_only_an_answer_of_the_expected_kind_reaches_the_webview` (line 657).

**Core checks again.** Core validates every request as if it came from an attacker. Test with a real Core: `q08_core_rejects_what_the_shell_forwards_when_it_is_invalid` (`apps/engine/tests/link.rs`, line 249).

**The shell checks Core too.** Before sending anything, the shell's link checks that the process holding the pipe runs as you and is the `delego-engine.exe` beside the desktop ([`check_server`](../../crates/delego-client/src/server.rs#L19); gate Q17, from M1 and T3.1). It starts Core itself if none is running.

---

## 4. Approvals: completed only in the native confirmation

This is ADR-012 and security.md §5.3. The WebView can ask for an approval; it can never complete one.

1. You press **Approve** on the page. The WebView sends `approval_decide` with the approval's id and `approve`; nothing else.
2. The shell's [`decide`](../../crates/delego-client/src/shell.rs#L1022) fetches **Core's own record** of that approval: not what the page shows. A denial is sent as asked (denying is always safe).
3. [`render_confirmation`](../../crates/delego-client/src/shell.rs#L672) writes the confirmation from that record: the action and its class, why it matters, the destination, the account, the payload, the artifacts, the start of the digest and when it expires. A record that contradicts itself (its subject names another digest) or has expired is refused; nothing is shown.
4. [`delego_win::dialog::confirm`](../../crates/delego-win/src/dialog.rs#L186) shows it as a Windows task dialog, modal to the Delego window, with Cancel as the default button. Cancel, Escape, Alt+F4, the close button and any failure all mean "not confirmed". Only one confirmation is open at a time. (Since M4 T4.1 the safe button is "Not now", and the approve button names the action and is enabled only a second after you tick "I have checked this action and its destination", so stray typing cannot approve: `security.md` §5.3.)
5. Only if you press **Approve in that dialog** does the shell send the decision, with the digest the dialog showed.
6. Core's rule, [`may_decide`](../../apps/engine/src/approvals.rs#L32): it records an approval only when the confirmed digest is exactly the approval's digest, and only from the desktop executable. The engine executable (`ctl`, the worker) cannot approve in a release build; development builds (`dev-approvals`) also accept `ctl`, for tests.

Tests:
- Core's rule: `q08_an_approval_completes_only_with_the_native_confirmation_of_its_own_digest` and `q08_a_release_build_takes_no_decision_from_the_engine_executable` (`apps/engine/src/approvals.rs`, lines 70 and 86).
- The shell: `q08_an_approval_the_webview_asks_for_is_completed_only_by_the_native_confirmation` (line 685: cancelled, nothing decided; confirmed, the digest shown is the one sent) and `q08_only_one_native_confirmation_is_open_at_a_time` (line 778).
- The real window and the real task dialog: `q08_in_the_real_window_an_approval_completes_only_in_the_native_confirmation` (`tests/integration/main.rs`, line 671): Approve in the page opens the dialog; Cancel there leaves the approval pending and the run waiting; Approve there lets the run finish.

What this protects against, and what not: a compromised page cannot approve anything, nor approve something other than what the dialog shows. It does not protect against other programs running as you, which can start the real executables (security.md §1). One weakness is known and decided: keys typed by accident while the dialog has the focus can reach it (Tab then Enter approved it once during testing). That is `ideas.md` I-9, to be fixed with M4's native confirmation task, before the first real action.

---

## 5. Files and keys: never through the window

The page never names a file and never sees a key. The shell asks you in a native window and sends Core only the result.

**Documents, skills and inbox files** (T3.7, T3.9). `document_choose`, `skill_choose` and `inbox_choose` take no path: at most a data class. The shell opens the Windows file dialog ([`delego_win::files::choose`](../../crates/delego-win/src/files.rs#L86), one at a time, modal), and only then sends `document.add`, `skill.import` or `inbox.add` with the path you chose ([`add_document`](../../crates/delego-client/src/shell.rs#L773), [`import_skill`](../../crates/delego-client/src/shell.rs#L797), [`add_to_inbox`](../../crates/delego-client/src/shell.rs#L819)). Closing the dialog sends nothing. The answer names the file, never its folder. For the inbox, Core copies the file only if the `inbox.read` tool would read it (text types, at most 1 MiB, UTF-8, the path rules), so a run never reads half a file or something it would refuse; the file's text stays marked "not verified".
Tests: `q08_a_document_or_skill_comes_only_from_the_shells_own_dialog` (line 814: a path or a name from the page refused before any dialog; nothing sent when nothing is chosen; the answer names the file only), `a_file_is_added_to_the_inbox_through_ctl_and_read_by_a_run` (`apps/engine/tests/library.rs`), and with the real window and the real dialog `t37_a_document_is_added_from_the_windows_file_dialog`.

**A provider's key** (T3.8). "Enter the key…" sends `key_enter` with the provider's id only. The shell reads the provider's credential name from Core (`provider.get`; only names under `delego/provider/` are accepted), shows the Windows credential prompt ([`delego_win::prompt::prompt_for_key`](../../crates/delego-win/src/prompt.rs#L152)), checks the key's shape ([`check_key_shape`](../../crates/delego-client/src/shell.rs#L878): 8 to 1,280 printable ASCII characters, no spaces or line breaks) and only then writes it to Windows Credential Manager ([`enter_key`](../../crates/delego-client/src/shell.rs#L929)). The prompt's output buffer and every copy of the key are overwritten with zeros. A wrong shape, a cancelled prompt or a failed write stores nothing and says so without repeating the key. The key crosses neither the page nor the pipe: the engine reads it from Credential Manager only when it calls the provider.
Test: `q08_a_key_goes_from_the_windows_prompt_to_the_credential_store_only` (line 917: the key reaches the store under the provider's name; the only message to Core is `provider.get` and no message contains the key; a wrong shape or a cancel stores nothing). Windows protects the credential prompt from other programs (they can neither read nor press it, observed), so typing into it is checked by a person, not by the window tests.

---

## 6. Live events and replay: the window keeps nothing

A run can take minutes, the window can be closed or crash, Core can restart. The rule: **the window shows only what Core has recorded, and rebuilds everything from Core each time it opens** (architecture.md §10.4).

- **Watching.** The page asks for a run's events with `run_watch`, giving a Tauri channel. The shell's [`watch`](../../crates/delego-client/src/shell.rs#L439) asks Core for every event after a `gseq` and passes the batches to the page through the channel, in order. When the pipe breaks it says `link.lost`, reconnects (the link starts Core again if it stopped), says `link.resumed` and asks again after the last event it passed on, so no event is lost or shown twice. It gives up after ten losses in a row without an event, so a broken Core cannot make it spin. The page shows "Live updates: live" or "reconnecting to the engine…" from these signals (`apps/desktop/src/useRun.ts`).
- **The end.** Core ends a watch only when the run has finished and no worker holds it any more (the worker releases its lease in a transaction of its own after recording the end; a watch ended at the terminal state alone could miss that last event, seen at T3.5).
- **Opening.** For each run, the window asks its state (`run_get`), its pending approvals and every event from the first. A run is shown as finished only when Core says so; the page never concludes it.

Tests:
- Gate Q12 with the real window: `q12_a_desktop_killed_during_a_run_and_opened_again_shows_the_run_as_core_has_it` (`tests/integration/main.rs`, line 622). A run waits for an approval; the desktop is killed the way a crash kills it; the run in Core is unchanged; the reopened window shows exactly Core's status, event count and pending approval, never a terminal state Core did not record; the approval is then decided elsewhere and the window follows the run to its end.
- The shell's watch across a Core restart: `apps/engine/tests/link.rs`.

**How the window tests read the window.** The real development desktop runs against a real Core; the test reads the window through Windows UI Automation (the accessibility tree a screen reader reads), presses page buttons through it, and presses the native dialogs with their own Windows messages: `TDM_CLICK_BUTTON` for the confirmation, the dialog's commands for the file dialog. Neither depends on which window is active. The window tests run one at a time. `bash ci/ui-suite.sh 20` runs them 20 times in a row: Q12, the Q8 confirmation, answering an agent's question (T3.6b), adding a document (T3.7) and W1 from the window (T3.9). On 9 November 2026 it passed 20 consecutive runs, and Windows CI runs the same tests on every push to `main`.

---

## 7. W1 from the window

W1, the evidence report of M2, now runs from the app alone (T3.9): a document added in the Library, a note added with "Add to the inbox…" and named in the objective, the Investigator agent (the `delego/evidence-report` skill) and a qualified model chosen in Assign work, the brief checked by Core before anything runs, the run followed live, the report read with each citation naming its document and opening its passage, and "Check the run by code" showing the acceptance check. Test with a fake provider: `t39_w1_runs_from_the_window_and_passes_its_check`. Live on `deepseek-flash` (`anthropic-messages`) on 9 November 2026, with synthetic documents: [evidence](../milestones/evidence/M3-W1-from-the-ui-deepseek-flash-anthropic-messages.json).

---

## 8. What is not done, and why

- **The M2 item left open** was closed on 13 November: `gemini-3.5-flash` qualified on Gemini's free quota over five days, and W1 ran live on it (`openai-chat`), checked by code. The check was fixed on the way: a model call retried after a provider error has a context manifest for each attempt.
- **Stray typing in the confirmation** (I-9): decided for M4, before the first real action.
- **The release signature check.** The shell checks Core's user and executable path; checking an Authenticode signature needs signed builds, which come with the installer (M6).
- **Tauri's isolation pattern** is not used: every command is already refused unless granted, and checked in Rust twice (shell and Core). Reconsidered if the frontend takes third-party UI packages (sources.md).
- **Agents are presets of the app** in M3; their definitions move into Core in M5. **Cost** is shown as tokens: providers report tokens, not prices, and no price is configured.

---

## 9. Checking it yourself

```text
cargo test -p delego-desktop --test q08_command_surface        # Q8: the command surface, approvals, dialogs, the key
cargo test -p delego-engine --features dev-approvals,dev-fakes --test link    # Q8 with a real Core; the watch across a restart
cargo test -p delego-engine approvals                           # Core's approval rule
cargo test -p delego-engine --features dev-fakes --test library # the inbox and W1 through ctl
bash ci/ui-suite.sh 20                                          # Q12, the Q8 confirmation and the T3.6b, T3.7, T3.9 window tests, 20 times (opens the window)
```
