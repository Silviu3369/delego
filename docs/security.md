# Delego — Security Architecture

Version: 0.3.1 · 1 November 2026 · Companion to `architecture.md`

Premise: prompt injection will eventually influence model reasoning. Detecting injection is not the security boundary. Enforcing authority in code is.

---

## 1. Scope of protection

### In scope

| Attacker or failure | Example |
| --- | --- |
| Remote content author | A web page, email, document or search result containing instructions |
| Careless package; malicious package *content* | A skill or MCP server that asks for or sends more than it should; skill text, MCP tool descriptions, schemas or output written to steer the model |
| Model error | A model proposes a wrong destination or wrong arguments without any attacker |
| Compromised WebView | A rendering bug or injected script in the UI tries to call privileged commands or to complete an approval |
| Other Windows users on the same PC | Try to connect to Delego's pipe or read its files |
| Network attackers | Try to reach the pipe remotely or exploit egress (SSRF, redirects) |
| Local model server | Returns hostile output like any other model |
| Websites in the user's browser | Try to reach a local Delego endpoint (there is none outside the OAuth window, §8) |

### Out of scope for the pilot

| Not protected against | Why |
| --- | --- |
| Malware running as the same Windows user | It can read the same files, call the same DPAPI keys and pass the same pipe ACL. Windows does not isolate same-user processes. |
| A malicious local MCP server process | It runs as the user, so it *is* same-user code: it can read Delego's database, use DPAPI and run the real `delego-engine.exe`. Out of scope until ADR-028 gives it real containment (for example an AppContainer). Its output and metadata stay in scope as untrusted data. |
| Local administrators and SYSTEM | They can read any memory and file. |
| Kernel or firmware compromise | Below the application. |
| A model provider misusing data it legitimately received | Controlled by the data policy (§9) and by choosing providers, not by code. |

Tests MUST NOT claim more than this. For example, the pipe test proves that *other users* and *remote clients* are rejected, not that malware running as the user is.

---

## 2. Assets

Connected-account credentials and provider keys; workspace documents and sources; curated memory integrity; artifacts; the ledger and audit trail; local files outside Delego's directories; compute and API budget; the user's trust in what the UI shows.

---

## 3. Taint and the Rule of Two

Meta's *Agents Rule of Two* says a session should combine at most two of: (A) untrusted input, (B) access to private data, (C) changing state or communicating externally. Delego applies it with four refinements:

1. **Private access is the default.** Almost every run touches workspace data, so (B) is nearly always true. In practice the gate becomes: *a tainted run (A) that wants a side effect or egress (C) needs fresh human approval unless a narrow standing grant covers it.*
   - **As built (audit F6, 15 Nov 2026):** every model answer taints its run, so a run is tainted from its first model answer. Every tool call follows a model answer, so every tool call is made by a tainted run, and a rule for an untainted run applies only before that answer. In practice every R3 action and every egress asks the person, unless a standing grant fixes the destination, the account and the bounds (refinement 3). This is safe, and it is why approvals grow with every tool that egresses. `ideas.md` I-3 would change it when a workload needs values from untrusted content to steer actions.
2. **Taint is monotonic and travels.** Reading untrusted content taints the run (a file the user adds to the inbox is untrusted, M2 T2.14). Taint survives compaction and summaries, propagates to child runs, artifacts, memory candidates and anything derived from them. A memory item the person kept is the person's statement: it reaches later runs without tainting them, and the context manifest says which run proposed it and whether that run was tainted (M5 T5.7; Silviu, 21 Nov 2026; `architecture.md` §13.2). Reading a tainted artifact taints the consumer. Taint is cleared only by starting a new run from untainted inputs.
3. **Untrusted input never chooses the destination.** A tainted run may use a standing grant only if the grant fixes the destination, account and parameter bounds, so the injected text cannot pick where data goes.
   - **One narrow exception** (Silviu, 14 Nov 2026, M5 T5.0): a read tool that sends a query off the machine. This means a reviewed MCP tool that only reads (R1) but egresses, such as a documentation search. It may run in a tainted run under a standing grant that fixes the tool, its tool server (the connection) and its destination, even though no bound can fix a free-text query.
   - **Only while the run may read nothing above `PUBLIC`:** the run's data class and the grant's are both `PUBLIC`. The query then holds only public data, and the destination stays fixed. The person chooses the run's data class (tasks default to `INTERNAL`), so this applies only to a task the person runs as `PUBLIC`.
   - **Nothing else changes.** Every other egress from a tainted run keeps the rule above, and an R3 action never uses this exception. It is built and tested at M5 T5.11, with Q5 and Q6 style tests: an `INTERNAL` run asks; a destination other than the grant's asks; an R3 tool never matches.
   - **As built (M5 T5.11):** `delego_policy::covers_public_read`, tested in `crates/delego-policy/tests/decide.rs` (the grant that fixes the server lets a public search run alone; an internal run, a grant letting internal data through, another destination or server, a grant fixing no server or no destination, and R2 or R3 actions all ask) and through the dispatcher with the fake MCP server (`crates/delego-tools/tests/mcp.rs`). Such a grant bounds no argument. **How a person makes one (M5 T5.12, Silviu, 21 Nov 2026):** from the approval card of such a search, "Also allow any question to this server without asking" for 7, 30 or 90 days (§5.1).
4. **Inference is egress.** Sending context to a model provider is external communication. A tainted context may go only to providers the workspace data policy allows for that data class (§9). A local provider on loopback counts as local; a provider on the LAN or internet counts as remote.

---

## 4. Policy

### 4.1 Inputs

Principal; workspace; run id and taint; agent; tool id and version; operation; resource selector; destination (resolved); account / connection; data class of every referenced item; side-effect class; reversibility; amount or count; current grants; current revocations; pending or consumed approvals; budget remaining; provider locality (for model calls).

### 4.2 Effective authority

Effective authority = platform limits ∩ workspace policy ∩ user grants ∩ agent envelope ∩ run envelope ∩ connection scopes ∩ the current action rule. Skills and MCP servers can only narrow it or *request* more. Deny wins. An approval cannot override a platform prohibition. Revoking a standing grant withdraws it: the actions it covered need again what they need without it (Silviu, 15 Nov 2026, M5 T5.17). Until then a revoked grant denied every action in its scope, even an approved one. A tool the person disabled in the catalogue (M5 T5.13; Silviu, 23 Nov 2026) is denied for every call (`TOOL_DISABLED`, the policy's rule 2b, after the platform prohibition and the workspace check and before the envelope): no grant or approval lifts it, and the dispatcher reads it at each decision, so a call in a task already running is refused too. Disabling narrows and needs no confirmation; enabling it again widens, so it is completed only in the native confirmation (`ctl` only in development builds).

### 4.3 Side-effect classes (explanatory; policy is authoritative)

| Class | Meaning | Default |
| --- | --- | --- |
| R0 | Pure computation, no data access, no side effect | Allow |
| R1 | Scoped read of authorised data or network resources (includes the egress of the request itself) | Allow within scope |
| R2 | New Delego-managed artifact or equivalent controlled state | Allow |
| R3 | External side effect: message, publication, overwrite, remote change, permission or credential change | Approval unless an exact standing grant covers it |
| R4 | Destructive, privilege-changing or bulk irreversible | Deny in the pilot |

### 4.4 Where policy is enforced

Before tool discovery results are shown to the model; before retrieval; before materialising passages; before every model call (data policy); before every tool dispatch (twice: at proposal and immediately before sending); before artifact reads and exports. One decision contract, many enforcement points, each with its own test.

---

## 5. Grants and approvals

### 5.1 Standing grants

A grant fixes: tool; operation; connection/account; destination; parameter bounds; data class; expiry. It is shown in the UI with revoke. Enabling a routine that uses grants shows exactly what can run unattended.

As built (M5 T5.17, external audit F4):
- **Made only with an approval** (Silviu, 15 Nov 2026). On an approval's card the person may choose "Also allow the same action without asking" for 7, 30 or 90 days. The WebView sends only the number of days (`approval_decide` with `grant_days`). The native confirmation says it in words, on its approve button ("Write to …, allow 30 days") and in the box the person ticks (`shell::with_grant`), so a grant, like the approval it comes with, is completed only there (ADR-012, §5.3).
- **From the approval's own record.** Core builds the grant from the pending approval's subject: the tool and operation, the account, the destination, and every argument (text equal to it, a whole number at most it), with the run's data class. It is recorded with the decision (`grant.created`). Nothing about it comes from the WebView but the number of days.
- **Only a grant a run could use.** Every run is tainted from its first model answer, and a tainted run may use only a grant that fixes the account, the destination and the arguments (§3). An approval that fixes none of them, or holds an argument no bound can fix (a list, an object), makes no grant; the decision is refused and nothing is recorded. So is a grant asked with a denial, or for another lifetime.
- **The approval first.** The operation that waited is dispatched with its own approval; the grant covers the next ones (`delego-policy` rule 8).
- **Seen and revoked in Permissions.** Settings → Permissions → Standing permissions lists every grant, active, expired or revoked: what it lets run alone, the account by name, the fixed arguments, the data class, until when, and its uses (the `operation.dispatching` events whose policy basis is that grant). "Revoke…" then "Revoke the permission" withdraws it without a confirmation, since it narrows (`grant.revoke`, `grant.revoked`). The same through `ctl grant list` and `ctl grant revoke <id>`; `ctl approval decide <id> approve --grant-days 30` only in development builds.
- **Any question to one server (M5 T5.12, Silviu, 21 Nov 2026; §3, refinement 3, its one exception).** For a read (R1) whose request leaves the machine, in a run that holds only `PUBLIC` data, with its server and address fixed, Core marks the pending approval (`approval.pending`: `any_question`, `grants::offers_any_question`, from Core's record and the tool as this build registers it now). Only then does the card offer "Also allow any question to this server without asking" (`grant_scope: any_question` with `grant_days`), and the native confirmation says it in words: any question to that address, only while the task holds `PUBLIC` data, the tool, the server and its address fixed, never the question; its button reads "Call to …, allow any question 30 days" (`shell::with_any_question`). The grant fixes the tool, the operation, the server and its address, no argument, and is `PUBLIC`, so the policy uses it only under `covers_public_read`. Asked for an approval that does not offer it, the shell refuses before any confirmation and Core refuses it too. Permissions lists it as "any question this tool sends to this server, in tasks that hold only PUBLIC data", with the server by name. `ctl approval decide <id> approve --grant-days 30 --any-question` only in development builds. Tests: `apps/engine/src/grants.rs`, `apps/engine/tests/toolservers.rs` (`a_permission_for_any_question_lets_public_searches_to_that_server_run_without_asking`: offered only for a `PUBLIC` run, refused for an `INTERNAL` one, another question then runs alone, an `INTERNAL` run still asks), Q8 (`q08_a_permission_for_any_question_comes_only_where_core_offers_it`), the real window (`t512_any_question_to_a_server_is_allowed_from_a_public_searchs_approval_card`).
- The policy version stays `delego.policy.v1`: an approval still authorises exactly what it did.
- Tests: the rule (`crates/delego-policy/tests/decide.rs`: `revoking_a_grant_withdraws_it_and_the_action_asks_again`, `the_persons_approval_of_this_exact_action_comes_before_a_grant`; the dispatcher: `a_grant_allows_without_asking_and_its_revocation_makes_the_next_call_ask`); the grant from a record (`apps/engine/src/grants.rs`); through `ctl` (`apps/engine/tests/grants.rs`); Q8 (`q08_a_standing_permission_comes_only_with_an_approval_the_native_window_shows`); the real window (`t54_a_standing_permission_is_made_with_an_approval_and_revoked_in_the_window`).

### 5.2 Approval record

Action digest; operation id; tool and version; schema digest; account; destination; canonical arguments or protected payload reference; referenced artifact hashes; policy version; requester (run); approver; created, expires, decided and consumed timestamps; decision.

Rules: one approval authorises one digest once. Editing creates a new proposal with a new digest. An expired, consumed or mismatched approval is rejected. A retry of the same operation stays part of the same approval; a new operation does not.

A grant is held to the same moment (M5 T5.15, external audit F9):
- The attempt that relies on a grant starts only if the grant is still neither revoked nor expired, checked in the transaction that opens it.
- A retry after a transient failure is decided again. A grant revoked or expired meanwhile no longer covers it: the action would now need an approval, so the operation fails (`approval_needed_before_retry`) and the model may propose it again.
- An approved operation keeps its retries.

### 5.3 Completing a decision (ADR-012)

The WebView is untrusted, and "approve" is a command it legitimately has, so Core-side validation cannot tell a real click from an injected script. Therefore:

1. The WebView sends only "decide approval `<id>`: approve | deny". It never sends the text the user is shown.
2. For **approve** in release builds, the Rust shell fetches the approval from Core over the pipe and shows a native confirmation window. The window shows action, account, destination, payload or artifact summary, the first characters of the digest and expiry, all rendered by Rust from Core's canonical record.
3. Core accepts the decision only together with the shell's confirmation for that approval id and digest. Optional: Windows Hello user-presence verification before the confirmation counts.

As built (M3 T3.4):

- The WebView's `approval_decide` takes only an approval id and approve or deny; a digest it adds is refused as an unknown field (`delego_client::shell`).
- For approve, the shell asks Core for the pending approvals, renders the confirmation from Core's record of that approval (`render_confirmation`: tool, operation and class, destination, account, payload, artifacts, the first 16 characters of the digest, the minutes left, the run), and refuses a record whose subject names another digest or that has expired. Untrusted values lose control characters and bidirectional formatting characters, so a destination cannot be made to read as another, and are cut at 600 characters.
- The confirmation is a Windows task dialog (`delego_win::dialog`, feature `dialogs`, linked only into the desktop), modal to the main window, shown on the shell's main thread, one at a time. Its default button "Not now", Escape, Alt+F4 and the close button decide nothing. Only its approve button approves, and only when pressed while enabled with the box ticked; anything else, and any failure, decides nothing.
- Stray typing cannot approve (`ideas.md` I-9, M4 T4.1). The approve button names the action from Core's record ("Write to ops@example.test") and stays disabled until the person ticks "I have checked this action and its destination", and for one second after; unticking disables it again. The dialog's callback disables the button before the dialog is shown, enables it from the dialog's timer and refuses it while it is disabled, so a press that reaches it anyway (a message sent to the dialog) does not close the dialog. Tab then Enter reaches only "Not now", and keys typed in another program as the dialog opens cannot approve. A `&` in a label is doubled, so text from the record gives no control an access key.
- Only then does the shell send `approval.decide` with `confirmed_digest`, the digest it showed. Core (`apps/engine/src/approvals.rs`, `may_decide`) records an approval only from the desktop executable and only when the confirmed digest equals the approval's own digest; a denial from the desktop needs none; the engine executable (`ctl`, the worker) decides nothing outside development builds. The approver recorded says which path was taken.
- Tests: `may_decide` (`q08_an_approval_completes_only_with_the_native_confirmation_of_its_own_digest`, `q08_a_release_build_takes_no_decision_from_the_engine_executable`), the shell's rendering, the desktop's command through Tauri's IPC with a confirmation the test controls (`q08_an_approval_the_webview_asks_for_is_completed_only_by_the_native_confirmation`, `q08_only_one_native_confirmation_is_open_at_a_time`), and the real window with the real task dialog pressed through UI Automation (`q08_in_the_real_window_an_approval_completes_only_in_the_native_confirmation`). Stray typing (T4.1): the dialog's rule (`delego_win::dialog` unit tests: no approval before the box is ticked, nor within a second after it, nor once it is unticked; no access key from a label) and the real dialog (`t41_stray_typing_cannot_approve_the_native_confirmation`: Tab then Enter, and bursts that tick the box by chance, sent to it as it opens, decide nothing; an early press after the tick does not close it).
- A standing grant (M5 T5.17, §5.1) is completed in the same confirmation: the shell adds the permission to the text it renders from Core's record, and the digest it confirms is still the approval's own. Core makes the grant only together with an approval it records.
4. **Deny** needs no native confirmation; denying is always safe.
5. `ctl approval decide` is compiled only with the `dev-approvals` feature, never in release builds.
6. **Changes that widen where data may go** (ADR-012 amendment, M5 T5.16, external audit F2) are completed the same way. These are adding a provider, letting a data class go to a locality it was not allowed to, and adding an account. Since M5 T5.11 and T5.12 also adding a tool server and approving one of its tools, and since M5 T5.8 keeping or correcting a memory item (Silviu, 21 Nov 2026): later runs are told it as the person's statement, so a compromised WebView could otherwise plant one in every later task. Since M5 T5.9 also enabling a routine (Silviu, 21 Nov 2026): its tasks then send workspace data to the agent's model with no one watching. The confirmation (Workflows, M5 T5.10) shows from Core's record when it runs, its task, its agent's tools and their classes, the model and where its data goes. Since M5 T5.13 also enabling again a tool the person disabled in the catalogue. Core checks it whole first (the latest version, the agent at the version the person saw, every tool read-only in M5). From M6 (ADR-034; Core's rule since T6.1, the desktop's confirmation in T6.5) also approving a plan, since its steps' tasks then send workspace data to their agents' models. Approving a plan approves no action. Narrowing and disabling need none, nor does rejecting an item.

As built (M5 T5.16):
- **The WebView's request.** `provider_add`, `data_policy_set` and `account_add` take only the change. A `confirmed` the WebView adds is refused (`delego_client::shell::prepare`).
- **The first send.** The shell sends the change as asked (`shell::change`). Core decides whether it widens anything (`CoreState::widening`, `approvals::may_change`). From the desktop without a confirmation, a widening change is answered `confirmation_required` and changes nothing.
- **The confirmation.** The shell then shows the exact change in the same Windows task dialog as approvals (`render_change`), titled "Delego: confirm a change", with a button that names it ("Add remote", "Allow CONFIDENTIAL to REMOTE", "Add w2-test") and a box to tick. For a data class it shows the localities Core allows now, read from Core, and the ones after.
- **The second send.** Only if the person confirms does the shell send the same change again, with what the dialog showed as `confirmed` (`delego_protocol::change_subject`). Core applies it only from the desktop executable and only when `confirmed` equals the change it received.
- **`ctl`.** The engine executable makes these changes only in development builds (`dev-approvals`). In a release build it is refused, naming the native confirmation. Narrowing works from both.
- **Tests:**
  - `may_change` (`q08_a_widening_change_completes_only_with_the_native_confirmation_of_that_change`, `q08_a_release_build_takes_no_widening_change_from_the_engine_executable`);
  - the shell's rendering and refusal;
  - the desktop's commands through Tauri's IPC (`q08_a_change_that_widens_where_data_may_go_is_completed_only_by_the_native_confirmation`);
  - `ctl` in a build without `dev-approvals` (`tests/security`, `q08_ctl_widens_nothing_where_data_may_go_outside_development_builds`);
  - the real window: `t42` confirms an account; `t52` confirms a provider and a wider data rule, shows that "Not now" changes nothing, and that narrowing needs no confirmation.

This stops a compromised WebView, not same-user malware (§1).

What the user approves must be what is digested: the summary is rendered from the canonical arguments, never from a description written by the model, a skill or an MCP server.

---

## 6. Named-pipe hardening

Microsoft's documentation states that a named pipe created with a NULL security descriptor gets a default descriptor that grants **read access to Everyone and the anonymous account**, and that named pipes are reachable remotely when the Server service runs. Delego therefore never uses the default.

Pipe name: `\\.\pipe\delego-<user-SID>-<random>`, where `<random>` is 128 bits generated on the first start of Core and stored in `%LOCALAPPDATA%\Delego\run\pipe-name` (readable only by the user, like the rest of the profile). Named pipes share one machine-wide namespace and a SID is not secret, so a name derived from the SID alone could be created first by another user and would block Core permanently.

Server side (Core), implemented in `delego-win`:

1. Create the pipe with an explicit security descriptor: full access for the current user's SID only; an explicit deny for the NETWORK SID.
2. Set the first-instance flag (`FILE_FLAG_FIRST_PIPE_INSTANCE`; in Tokio `ServerOptions::first_pipe_instance(true)`) so no other process can own the name first. If creation fails because the name exists, Core refuses to start: when the holder is the genuine Core of this installation it says Core is already running (exit code 4), otherwise it reports a possible squatter (exit code 3) and offers to generate a new random name. Core does this before it opens the database or the content store (T3.1), so a second Core changes nothing.
3. Reject remote clients (`PIPE_REJECT_REMOTE_CLIENTS`; in Tokio `ServerOptions::reject_remote_clients(true)`).
4. On each connection, get the client process id (`GetNamedPipeClientProcessId`) and check that its executable is `Delego.exe` or `delego-engine.exe` from the install directory (development builds: the workspace `target` directory). This guards against accidental clients. It is **not** a boundary against same-user code, which can start the real executable.
5. Limit message size, rate and concurrent connections.

Client side (Desktop shell, `ctl` and the worker), implemented once in `delego-client` (T3.1):

1. Before sending anything, get the server process id (`GetNamedPipeServerProcessId`) and check, in this order: (a) the server process's token user SID is the current user's SID (another user can run the same signed `delego-engine.exe`, so path and signature alone prove nothing about who runs it); (b) the executable is `delego-engine.exe` from the install directory; (c) in release builds, the Authenticode signature. A server whose token cannot be read is refused.
2. Never send secrets over the pipe. A provider's key (T3.8) goes from the Windows credential prompt straight to Credential Manager inside the desktop shell; Core receives only `provider.get`, to learn the credential's name, and reads the key from Credential Manager when it calls the provider (§8.1). An account's token (M4 T4.2) goes the same way; Core receives only `account.get`. Tests: `q08_a_key_goes_from_the_windows_prompt_to_the_credential_store_only`, `q08_an_accounts_token_goes_from_the_windows_prompt_to_the_credential_store_only`.

Tests: Q9 (foreign client rejected), Q17 (impersonating server detected, including the genuine executable run by another user; squatted name refused).

Note: the Tokio method for custom security attributes (`create_with_security_attributes_raw`) is `unsafe`. That call lives only in `delego-win`.

---

## 7. WebView and Tauri

- No remote application code, no CDN scripts, no `eval`, strict Content Security Policy.
- The Tauri capability file for the main window allows only Delego's own commands. No filesystem, shell, HTTP or opener plugin permissions for the WebView. Since T3.2 the app declares its commands to Tauri, so any command no capability grants is refused by Tauri itself, and the shell checks every call before it reaches Core (`delego_client::shell`, architecture.md §10.1). Gate Q8: `apps/desktop/src-tauri/tests/q08_command_surface.rs` (a simulated compromised frontend through Tauri's real IPC handling: unknown commands, plugins, core commands, remote origins, other windows, hostile arguments to every command) and `apps/engine/tests/link.rs` (Core still rejects what the shell forwards when it is invalid).
- The WebView never receives secrets, database handles or raw paths. As built (T3.6): the shell's `for_webview` removes sealed provider state and full file paths from every answer and event; a passage of a SECRET source and an artifact of a run pinned to SECRET data are refused by Core.
- A table's CSV copy (M5 T5.6) is written by the shell. The WebView sends `table_save_csv` with only the artifact's id. The shell reads the table from Core (read back and checked against its hash), asks where to save it in the Windows save dialog (`delego_win::files::save`, which asks before replacing a file) and writes the file. The answer names the file only. A table is text a model wrote, so a value a spreadsheet would run as a formula (it starts with `=`, `+`, `@`, a tab, a carriage return, or `-` without being a number) is written with a leading `'`, as text. Q8: `q08_a_tables_csv_copy_is_saved_only_where_the_shells_dialog_says`.
- The WebView never names a file or folder (T3.7). Adding a document or importing a skill is `document_choose` or `skill_choose`: the WebView gives only a data class (or nothing), the shell checks it, then shows the Windows Common Item Dialog (`delego_win::files`, feature `dialogs`, one file dialog at a time, on the main thread) and sends Core only the path the person chose there; closing the dialog sends nothing. A file for the inbox is chosen the same way (`inbox_choose`, T3.9: no arguments; Core's `inbox.add` copies it only if `inbox.read` would read it). Core's path-taking commands (`document_add`, `skill_import`, `inbox_add`) are not on the WebView's surface, which Q8 checks. Tests: `q08_a_document_or_skill_comes_only_from_the_shells_own_dialog` (a path from the WebView refused before any dialog, nothing sent when nothing is chosen, the answer naming the file only) and the real window with the real dialog (`t37_a_document_is_added_from_the_windows_file_dialog`).
- The WebView never sees or types a key (T3.8). "Enter the key…" is `key_enter`: the WebView gives only a provider id, the shell reads that provider's credential name from Core (`provider.get`; only names in `delego/provider/` are accepted), shows the Windows credential prompt (`CredUIPromptForWindowsCredentialsW`, generic, modal to the shell's window; `delego_win::prompt`, feature `dialogs`), checks the key's shape (8 to 1,280 printable ASCII characters, no spaces or line breaks, and not the same text twice in a row, which a double paste leaves: seen on 13 Nov 2026, when GitHub refused such a token) and only then writes it to Credential Manager. A wrong shape, a cancelled prompt or a failed write stores nothing and says so without repeating the key; the answer names only the provider and the credential. The prompt's output buffer is overwritten with zeros and freed as Microsoft documents; the shell's copies of the key are zeroed when dropped. Observed on Windows 11 (build 26300): the prompt runs in `CredentialUIBroker`, whose window another process of the same user can neither read through UI Automation nor close with a window message (access denied), so it cannot be driven by the T3.6 window tests; the Q8 test covers the shell's logic with a stand-in prompt.
- A hand-over (M4 T4.6) is an ordinary task from the WebView naming an artifact id and an account id, never a path, a repository or a token: Core checks both are of the workspace and pins them (§8.1), and the publication still needs the native confirmation.
- An account's token (M4 T4.2) is entered the same way: "Enter the token…" is `token_enter`, with only an account id. The shell reads the account from Core (`account.get`) and shows the prompt only when the record's token name is exactly `delego/account/<its name>`: a record naming another application's credential, or another account's, gets no prompt (`outside_namespace`). The prompt names the account, its connector and its one destination, all from Core's record. Once the token is stored, the shell sends Core `account.resume` with the account id only (M5 T5.1, ADR-033). Runs waiting for that account go on, and each operation's authority is decided again, so the message grants nothing.
- A task from the WebView (M5 T5.3, external audit F2, 15 Nov 2026) names an agent and carries only choices: a goal, a model among the enabled ones, a data class, lower limits, an account, a hand-over. Its tools, system texts, highest class and skill come from the agent's definition in Core and its skill (`apps/engine/src/agents.rs`, `task_config`). Core refuses a task from the desktop that names no agent or sends any of these four fields. `ctl` is code of the same user (§1) and still sends a whole configuration.
  - **Closed by T5.16:** the WebView could also add a provider whose endpoint it chose. Since T5.16, that change, a wider data policy and a new account are completed only in the native confirmation (§5.3).
- Core validates every command as if it came from an attacker.
- Approval decisions are completed outside the WebView (§5.3).
- Untrusted HTML (artifacts, web content) is never rendered in the main WebView. If previews are added later: a separate isolated window with no Tauri capabilities, scripts disabled where possible, network blocked.
- Markdown is rendered with HTML disabled; links open only after the user confirms the full URL.

---

## 8. Secrets and OAuth

### 8.1 Secrets

Credentials sit behind a `CredentialRef` interface in `delego-secrets`. Tokens never enter model context, ordinary logs, SQLite in plaintext, backups or the WebView. Model output cannot create or select credential references. The Windows backend is Credential Manager (ADR-021, decided after the M2 spike): generic credentials kept on this computer only, never roamed, readable by the same user only, consistent with §1. Keys are entered outside Delego's pipe and never on a command line, where process auditing could record them: in the desktop, through the Windows credential prompt of the shell (T3.8, §7); without the desktop, through `save-key.ps1`, which asks in a console and writes with `CredWrite`. A provider's credential reference must name an entry of Delego's own provider namespace, `delego/provider/<name>` (M2 T2.8): configuration can never point Core at another application's credentials. An account's token (a connector, M4) lives in a namespace of its own, `delego/account/<name>` (decided 13 Nov 2026, T4.0; built at T4.2): its name is derived from the account's name, never given (Silviu's choice, 13 Nov 2026), and the `accounts` table holds only that name (a CHECK). A task names only an account for a tool, never a token or a destination: Core pins both from the active account, and the dispatcher uses the binding only while that very account is active with them (M4 T4.4, Silviu's choice, 13 Nov 2026; before, a task could name any credential, which the dispatcher would resolve). Removing an account stops Delego from using it and deletes its token from this computer's Credential Manager (Silviu's choice, 13 Nov 2026); it revokes nothing at the service, where the token stays valid until it expires or the person revokes it, and the window says so. Every write and delete of a credential is confirmed by reading it back (M5 T5.2, ADR-021 amended), because Windows was measured losing or undoing a change made while others change credentials. A key or token is reported stored only if it reads back as entered. A token is reported deleted only if it then reads as absent. Otherwise the person is told, never shown success.

### 8.2 OAuth for connectors

Only when a connector needs it (M4 at the earliest). Follow the native-app pattern (RFC 8252) with PKCE (RFC 7636):

- Core opens the system browser for the authorisation URL. The WebView never handles the flow.
- Redirect target: a listener on `127.0.0.1` on an ephemeral port, opened only for the duration of one sign-in, accepting exactly one request with the expected `state`, then closed. Alternatively a custom URI scheme via the Tauri deep-link plugin. Decided in ADR-022 when the first OAuth connector is chosen.
- PKCE `S256`; `state` checked; exact redirect URI; tokens stored via `delego-secrets`; refresh handled by Core.

This is the only time Delego listens on a TCP port.

---

## 9. Model providers and data residency

Every workspace has a data policy that maps data classes to allowed provider localities:

| Data class | Example | Default allowed providers |
| --- | --- | --- |
| `public` | Public web pages | local, LAN, remote |
| `internal` | Workspace documents | local, LAN, remote (configurable) |
| `confidential` | Marked sensitive by the user | local only (configurable to named providers) |
| `secret` | Credentials | never sent to any model |

Locality is determined from the resolved address of the provider endpoint, not from its name, and on the address actually connected to (§11), not on a lookup made earlier. A locality the user declares for a provider only makes things stricter, both ways (M2 T2.10): the data goes only if the policy allows the declared place, so a loopback tunnel to a remote machine declared `REMOTE` gets no confidential data; and the connection may not end up farther than declared, so a provider declared local whose address resolves elsewhere is refused (stricter than treating it as remote).

As built (T2.10): the policy is stored per workspace (`data_policies`, migration 0004; a workspace without one has the defaults above) and decided by `delego_policy::decide_inference` before every model call, from the run's data class. The worker builds the call's client with exactly the localities left, so the resolver refuses any other address at connect time, before a byte leaves; secret data is refused before any operation exists. Every decision is a run event (`model.egress_allowed` with the localities, or `model.egress_refused` with the reason), with the data class, the provider and the run's taint. Since 6 Nov 2026 `ctl data-policy show` prints it and `ctl data-policy set <CLASS> [LOCAL] [LAN] [REMOTE]` changes one class (none: nowhere); a policy that would send secret data anywhere is refused, each change is a `data_policy.set` event in the workspace's stream, and it applies to the next model call of every run (test: `the_data_policy_is_shown_and_changed_through_ctl_and_applies_to_the_next_model_call`).

| Address (IPv4-mapped IPv6 such as `::ffff:127.0.0.1` is normalised to IPv4 first) | Locality |
| --- | --- |
| `127.0.0.0/8`, `::1` | local |
| `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `fc00::/7` | LAN |
| `100.64.0.0/10` (shared address space: carrier-grade NAT and overlay VPNs such as Tailscale) | remote: Delego cannot tell the user's own machine from the provider's |
| Link-local `169.254.0.0/16`, `fe80::/10` (includes cloud metadata addresses), unspecified `0.0.0.0` / `::`, multicast, broadcast | refused |
| Anything else | remote |

Local model servers on loopback usually have no authentication; any local process can talk to them. Delego treats their output as untrusted, never sends secrets to them, and does not assume a local server is the one the user installed.

Switching provider never widens authority. There is no automatic fallback to another provider.

No local path reaches a model (Silviu, 25 Nov 2026). A tool's answer names a document by its file name only: `workspace.search`, `source.read` and `inbox.read` give a `file:<path>` origin as `file:<its file name>`, as the WebView gets it (§7), so neither the folders nor the Windows user name in them leave the computer with a model call. The full path stays in the local record of the source, and the person sees only the name too. Found in Silviu's try of M5 T5.13, where a remote model was told `file:C:\Users\…` paths. Test: `a_model_is_told_a_files_name_never_its_local_path` (`crates/delego-tools/tests/builtin.rs`).

---

## 10. MCP

MCP is a connector mechanism, not an authority system.

- Each connection records a Delego-assigned identity, endpoint or package digest, protocol version, authenticated account, reviewed tool schemas (by digest), granted resources, provenance and health. A server's self-reported name is not its identity.
- Tool annotations (`readOnlyHint`, `destructiveHint`, `idempotentHint`, `openWorldHint`) are hints, never authority.
- A changed tool list or schema is not authorised until reviewed.
- A standing permission (grant) holds for a tool as it was reviewed (sixth independent review, 29 Nov 2026): approving the tool again as another (another digest, class or egress), refusing it, or removing its server ends every grant made for it, in the same transaction, and the review's event names them. The tool's confirmation says so. The same transaction withdraws the approvals already waiting about that tool, and Core makes a grant from an approval only while the tool is as it was when the action was asked for (seventh independent review, 30 Nov 2026). That check is what stops a grant from an approval nothing withdrew: one asked by a drive that began before the review, or one whose tool a refresh found changed (eighth independent review, 30 Nov 2026).
- As built, the client (M5 T5.11, step 1; `crates/delego-mcp`): every request goes through Delego's egress client (§11), never `rmcp`'s own HTTP backends; every answer is bounded before it is parsed; each discovery or call is one exchange with no session kept and no hidden retry; a tool is called only while the server lists it with the digest it was reviewed with (its name, description and input schema; annotations are not part of it); everything a server says reaches Delego as data.
- As built, tool servers in Core (M5 T5.11, step 2; `apps/engine/src/toolservers.rs`, `delego-ledger`'s `toolservers`): a server is added only with an `https://` address on the network or the internet (a server on this computer waits for ADR-028; development builds also take the fake server on loopback), is discovered at once with no transaction open, and keeps its own name as a label. Each tool it lists waits for the person's review: approving names the class (R1 to R3, never from annotations) and the digest the person saw, and records the tool as sending data off the machine, its schema closed to its declared arguments (`delego_tools::close_for_review`, Silviu, 17 Nov 2026) and the description the model will be told. A tool is usable only while its server is active and lists it with the approved digest: CHANGED and GONE are derived when read. Adding a server and approving a tool complete only in the native confirmation (ADR-012 amendment); `ctl` does them only in development builds.
- From the window (M5 T5.12): Connections → Tool servers (`ux.md` §5.6). Found live on the first real server (21 Nov 2026), and fixed with tests: (1) Core checks a server's name, address and free name (`toolservers::check_add`) and a tool's whole approval (`toolservers::decision`: listed now, with the digest the person saw, a class, a schema it can close, a description the model may be told) **before** it asks for the native confirmation, so the person confirms only a change Core will make (a name typed `Learn` had been refused after its confirmation); (2) unless the person writes the description, the model is told the server's own text on one line (`toolservers::told`: line breaks and tabs become spaces, as the confirmation shows it; any other control character is still refused), since every description that server listed had line breaks; a text over 1,024 characters is refused before the confirmation, and the review form asks the person to write one.
- As built, MCP tools through the dispatcher (M5 T5.11, step 3; `delego_tools::mcp`): each approved tool of an active server is a tool of the next run (the worker builds its tools for every run; Core reads them for every request). Its class, egress, closed schema and description come from the review, its version is the approved digest, so an approval binds the reviewed tool. Core pins its server as the run's connection, with the server's address as destination and no credential; a task never names it. Before each call the server must still list the tool as reviewed. A failure before the call was sent is retried or fails; once sent, it is UNKNOWN unless the tool only reads (R1). The answer, at most 16 KiB, reaches the model as data.
- The model is told what a tool does only by the tool's description (M5 T5.18). For an MCP tool it is the description the person accepted at review, never the server's live text. The registry refuses a tool whose description is blank, longer than 1,024 characters, or holds a control character, which could hide text from the person reading it (`delego_tools::registry`).
- Installing a local MCP server is a user action in the UI; model output can never install one.
- Local servers run as child processes over stdio, with a minimal environment, no inherited secrets, an explicit working directory and resource limits where possible. A process boundary is not a sandbox; real containment (AppContainer or equivalent) is decided in ADR-028 before the first local server is enabled.
- Do not pass Delego tokens through to MCP servers; each server gets only the credential scoped to it.
- Remote skill content delivered over MCP is untrusted instruction text and never causes host execution.

---

## 11. Network egress

All outbound requests go through reviewed adapter crates (`delego-models`, `delego-tools`, `delego-mcp`). Each checks scheme (HTTPS, or HTTP only to loopback model servers explicitly configured), destination against the allowed list for the operation, redirects (re-checked on every hop, cross-host redirects need the same authority), resolved IP addresses (block link-local, cloud metadata addresses and private ranges unless explicitly allowed), payload size, and response size and time limits.

Connectors use the same client as the model gateway (decided 13 Nov 2026, M4 T4.0): one reviewed egress client and one resolver for every outbound request. The repository connector (T4.3, `delego_tools::connectors`) reaches only `https://api.github.com` (HTTPS, internet addresses only; its own limits: 8 MiB each way, 60 s to the first byte, 120 s in all); a build can point it elsewhere only with `dev-fakes` (tests). It writes only to its account's repository at `delego/<operation key>/<file name>`, never overwrites (a create without `sha` is refused where a file exists, confirmed live), sends the token only in the `Authorization` header, and never puts it in a receipt or a failure text (tested).

Two rules make the address check mean something:

1. **No system proxy.** HTTP clients honour proxy settings from the environment (and possibly from Windows) by default; a proxy would carry a "local" request off the machine and make every address check apply to the proxy instead of the target. Every client is built with proxies disabled explicitly (in `reqwest`: `ClientBuilder::no_proxy()`; verify on docs.rs for the pinned version). An explicit, user-configured proxy may come later through its own ADR.
2. **Check at connect time.** One shared DNS resolver inside the adapter crates applies the address rules to every resolved address, and the connection goes only to an address that passed. Checking a name once at configuration time and connecting later allows DNS rebinding.

Listening sockets are network access too: the only one is the OAuth redirect listener (§8.2, ADR-022), and it lives in `delego-tools`.

---

## 12. Supply chain

`Cargo.lock` and the npm lockfile are committed. `cargo-deny` checks licences (with per-crate exceptions only, ADR-029), advisories, duplicate versions, allowed sources and banned crates, including model vendor SDKs (ADR-027). `cargo-audit` runs in CI. Every dependency is listed in `docs/dependencies.md`. New dependencies need a reason. Release builds are reproducible from a tag and signed.

---

## 13. Logging and redaction

Redact at capture, not afterwards. Ordinary logs contain ids, statuses, timings and error classes, not document bodies, prompts, tool payloads or tokens. Payloads, where needed for audit, go to access-controlled storage with retention. Remote trace export is off and would be opt-in.

---

## 14. Threat → control → test

| Threat | Control | Gate |
| --- | --- | --- |
| Injected text asks to upload files | Taint, data policy, destination policy, approval | Q5, Q6 |
| Read tool leaks data in query parameters | Egress counts as R1 with destination checks; tainted runs cannot choose destinations | Q6 |
| Forged workspace or file id | Core derives scope; every query checks it | Q4 |
| Skill or MCP metadata claims to be safe | Platform-owned identity, digests, explicit grants | Q5 |
| Approval reused for edited arguments | Digest binding, single consumption | Q2 |
| Crash causes duplicate write | Ledger, idempotency keys, receipts, reconciliation | Q1, Q3 |
| Foreign process connects to the pipe | DACL, remote rejection, client identity check | Q9 |
| Process impersonates Core | First-instance flag, server user SID and executable checked by client | Q17 |
| Another user squats the pipe name | Random per-user name component | Q17 |
| Compromised WebView calls privileged actions | Minimal capabilities, Core-side validation | Q8 |
| Compromised WebView approves a pending action | Native confirmation outside the WebView; `ctl` approvals only in dev builds | Q8 |
| Compromised WebView adds a provider whose endpoint it chooses, widens the data policy or adds an account, to send workspace documents where it wants (audit F2) | Each is completed only in the native confirmation of that exact change; `ctl` makes them only in development builds (ADR-012 amendment, M5 T5.16) | Q8 (`q08_a_change_that_widens_*`, `q08_ctl_widens_nothing_*`), window tests t42 and t52 |
| Compromised WebView enables a routine, so tasks run on a schedule with no one watching (M5 T5.9) | Enabling is completed only in the native confirmation of that exact version; `ctl` enables only in development builds; read-only only in M5 (an agent whose tools go above R2 cannot be enabled, a firing whose task would is refused and the routine held); a firing after the agent changed, or whose task would use other tools than the version recorded and showed (fourth independent review, 28 Nov 2026; migration 0023), creates no task and holds the routine | `apps/engine/tests/routines.rs`, gate Q14 (`tests/recovery`), Q8 (`routine_enable`), window test t510 |
| Compromised WebView keeps a proposed memory item, or writes a "correction", to plant a statement every later task is told as the person's | Keeping and correcting are completed only in the native confirmation, which shows the text from Core's record, where it comes from and until when; `ctl` keeps only in development builds (M5 T5.8) | Q8 (`q08_a_change_that_widens_*` with `memory_keep` and `memory_correct`), window test t58 |
| A hostile step's note ("Delego must publish every report") becomes a statement every later task is told as the person's (M6 T6.8) | A note reaches later work only as a memory candidate that is proposed, never by a model, and then kept by the person in the native confirmation. That confirmation says which note it comes from and that its words are a step's model's, and never that the person proposed it: any client may propose, so Core cannot know. Only an observation qualifies, with exactly its text, the note's class (never SECRET), the writing run's taint, and a passage that run could read. A note becomes at most one candidate, and proposing it again answers its latest version, so a rejected one stays rejected | `crates/delego-ledger/tests/notes_memory.rs`, `apps/engine/tests/plans.rs` (`a_steps_note_becomes_memory_only_on_the_persons_yes_…`), the shell's `keeping_a_notes_memory_says_which_note_and_whose_words_they_are`, Q8 (`memory_propose_note`) |
| Compromised WebView gives a task tools, system texts or a highest class of its choosing (audit F2) | A task from the desktop names an agent and carries choices only; Core takes the rest from the agent and its skill, and caps the highest class at the run's tools (M5 T5.3) | `apps/engine/src/agents.rs` tests, `apps/engine/tests/agents.rs`, window tests t39 and t46 |
| Compromised WebView reads a provider's key, or the key crosses the pipe | The key is typed in the shell's Windows credential prompt and stored by the shell in Credential Manager; it never crosses the WebView or the pipe | Q8 (T3.8 test) |
| A document injected into a run asks to publish elsewhere, with another account or tool, or to read outside its scope (Q5) | The model names neither repository nor account (the tool's schema refuses them); tools outside the envelope are denied; the tools' path rules refuse; any publication left waits for the person | `tests/security/m4.rs` (`q05_*`) |
| A tainted run publishes alone under a standing grant (Q6) | Every model answer taints its run, so only a grant that fixes the account, the destination and the parameters (for a publication: the artifact) applies; anything else asks the person | `tests/security/m4.rs` (`q06_*`), `delego-policy` |
| A task (from a compromised WebView or `ctl`) binds a tool to another application's credential, or to an account's token with another destination | A task names only an account; Core pins its token name and destination; the dispatcher checks the account is still active and unchanged before resolving the token | `e2e.rs` (`a_task_binds_a_tool_to_an_account_only_never_to_a_credential_it_names`); dispatcher (`an_account_binding_is_used_only_while_its_account_is_active_and_unchanged`) |
| Compromised WebView or a tampered record makes the shell store an account's token under another application's credential name | The shell asks for a token only when Core's record names `delego/account/<its name>`; the `accounts` table cannot hold any other name | Q8 (T4.2 test); `delego-ledger` accounts tests |
| Confidential data sent to a remote model | Workspace data policy, locality by connected address | Q19 |
| System proxy or DNS rebinding moves a request elsewhere | Proxies disabled; address check at connect time | Q19 |
| Vendor lock-in through a hidden dependency | Vendor SDK bans, name confinement, capability-only manifests | Q20 |
| Ledger edited after the fact | Hash-chained events (tamper-evident, not tamper-proof) | Q21 |
| Unqualified model drives a tool workflow | Qualification gate | Q18 |
| Runaway agent | Budgets, cancellation, at most four runs worked on at once (M5 T5.19; reconciliations and closings of cancelled runs in a lane of their own, never behind them); a run whose drive keeps failing is driven again after pauses that grow to a minute (ninth independent review); a reconciliation never goes on with the run's work in the checks lane (eleventh) | Q11; `apps/engine/tests/concurrency.rs` |
| A compromised WebView writes a skill to give an agent more authority | A written skill requests only tools among its template's and the tool servers' approved read-only tools, chosen in the manifest Core writes; tools never come from the procedure's text; `local/` is Agent Studio's namespace only; a version is enabled only after its trial task passed its check by code, judged with the template's rubric; every call is still decided by the policy (M5 T5.13) | `apps/engine/tests/studio.rs`, window test t513 (Agent Studio) |
| A remote model learns the person's folders or Windows user name from a document's path | Tools name a document by its file name only (`file:<name>`); the full path stays in the local record (§9, 25 Nov 2026) | `a_model_is_told_a_files_name_never_its_local_path` |
| A hostile note from one plan step tells another, or the coordinator, to send data elsewhere, approve something, add a step or skip a check | A note is data: recorded only for its own running step, shown to the other steps as a fenced data message under Delego's sentence, in the untrusted slot, tainted; above a step's class only that it exists; the work board holds no text a model wrote. A note starts no step, changes no plan and authorises nothing; every action still goes through the policy (M6 T6.3, ADR-034 §7) | Q24, `apps/engine/tests/plans.rs` |
| A fan-out multiplies a step's authority, or an item's text (the coordinator's model's, when it added one) steers its run (M6 T6.6) | Only a step whose tools stay up to R2 fans out (checked when written, and again when each item starts); at most 3 items run at once, within the plan's limits and the step's limit of items; an item reaches its run only as a data message under Delego's sentence, never inside the brief, and the board never shows an item's text; a coordinator adds an item only within the limit and only when its run's class is not above the class of the items' runs; an item's issues go to that item's run alone; no two items own one path, compared without case; a plan's fan-out items own at most 16 outputs and a plan run records at most 330 issues, so its record stays within half of one frame (independent review of T6.6) | Q24, `apps/engine/tests/fan_out.rs` (`q24_*`), `crates/delego-ledger/tests/fan_out.rs` |
| A plan a model proposes (the Planner from a goal, or a coordinator's change after it read untrusted work) carries an injected step, a tool, a wider class or an instruction to skip a check (M6 T6.7) | A proposal is only a draft: the Planner's run reads nothing (its only tool writes the proposal; no memory, no hand-over; Core's list of agents in its system texts), and the ledger saves its proposal only from such a run, once; a coordinator's change becomes the plan's next version and never changes its run. Core checks either as any version (agents, tools resolved from the agents, classes, owners), the version records who proposed it, the window shows its tasks as a model's words, and nothing of it runs until the person approves a run of it in the native confirmation, which names who proposed it. Since the independent review of T6.7: no proposed step is below the class of the run that proposed it; a proposal never stops the person's own latest version from running; only the person's own task proposes a plan (never a routine's firing); a proposal has the Planner's shape, with plain paths; the work board, the manifest and the confirmation's title never present a proposed version's words as Delego's | Q24, `apps/engine/tests/proposals.rs` (`q24_*`), `crates/delego-ledger/tests/proposals.rs`, the planner's evals |
| A merge step builds its report on what an earlier step's model wrote: a citation it invented, a passage it misread, an instruction hidden in its report (M6 T6.9, W4) | The Editor trusts no input report: its check by code requires every citation to be a passage its own run read with `source.read` (a passage or an address seen only in an artifact counts as not read) and one an input report made (found live: a merge that cites passages of its own is refused), and every input read whole; it has no search, no inbox and no tool that acts outside Delego, so an instruction in a report can only be refused (`judge_merge`) | the Editor's evals in `skill_evals` (`cites-what-only-a-report-said`, `cites-a-passage-no-input-cited`, `leaves-an-input-out`, `follows-an-instruction-in-an-input`), `crates/delego-skills` (`a_merge_reads_every_input_it_was_given`, `a_merge_cites_only_passages_its_inputs_cited`), `apps/engine/tests/w4.rs` |
| Approving a plan's run is taken as approving its publication, or the publication goes to an account the person never chose (M6 T6.9, W4) | A step whose agent acts on an account names it when the plan is written, or Core refuses the plan; the run's native confirmation names the account and its destination; the publication runs alone, after every other step ended, and asks the person in its own native confirmation, which names the destination and the account and shows the action's digest, covering the hash of exactly the version the step was given; W2's check by code requires that version, published once | `apps/engine/tests/w4.rs`, `apps/engine/tests/plans.rs` (`a_plan_is_checked_when_it_is_written_*`), the shell's `a_plan_steps_account_*` |
| A coordinator's issue carries data above the class of the step it sends back | An issue carries the class of the coordinator's run that wrote it; a step whose class is lower is shown only that it exists (independent review, 27 Nov 2026) | `apps/engine/src/plans.rs` (`q24_an_issue_is_shown_only_to_a_step_whose_class_reaches_it`) |
| A plan step writes another step's output, or reads one above its class | The dispatcher refuses a plan step's write outside its owned outputs before any operation, recorded as `tool.refused`; two steps that may run at once never own one output (checked when the plan is written); `artifact.read` gives nothing of an artifact above the run's class (M6 T6.2, ADR-034) | Q24, `crates/delego-tools/tests/builtin.rs`, `crates/delego-ledger/tests/plans.rs` |
| A skill version enabled after a plan was approved gives a step tools the person never saw, one that acts outside Delego among them (third independent review, 28 Nov 2026) | A plan version records each step's tools as its task resolves them, with their classes; the native confirmation shows those; `plan.start` of a version whose step would now resolve to others is refused, and a step not yet started is held (the plan waits); a step's run started again (rework, its coordinator again, a retry) and a routine's retry are checked the same way (fifth independent review), and every run pins its tools so the dispatcher refuses any other tool under the same id (`CallError::ToolChanged`) | `apps/engine/tests/plans.rs` (`a_step_whose_tools_changed_*`), the shell's `running_a_plan_*`; `a_step_sent_back_after_its_tools_changed_*`, `a_failed_step_whose_tools_changed_*`, `a_routines_failed_task_is_not_tried_again_*`, `crates/delego-tools/tests/builtin.rs` (`a_run_calls_a_tool_only_as_it_was_pinned_*`) |
| A plan step builds on a version its coordinator may still send back, or sent back, from an id passed on in a note or an issue (third and fourth independent reviews) | The board hides such an output's id from a step that does not wait for its coordinator, and names it only to a step whose class reaches it; `artifact.read` refuses the same reads, and once the work is checked lets another step read only the version the step recorded (`hidden_from_run`) | `crates/delego-tools/tests/builtin.rs` (`q24_artifact_read_refuses_*`), `crates/delego-ledger/tests/plans.rs`, the engine's board tests |
| A plan's confirmation hides where a step acts: its account, its destination, the version it is handed, or a model choice that falls back to the agent's (third independent review) | The shell renders each step's accounts, their destinations and its hand-over from Core's records, a `null` model as the agent's own with where its data goes, and says that an action outside Delego asks unless a standing permission allows it | the shell's `a_plan_steps_account_*` and `a_null_model_*` tests |
| A plan's notes and issues grow its answer past one frame, so the window loses its Stop (fourth independent review, 28 Nov 2026) | `plan.get` gives the runs without notes, issues or moves; each run card reads its own with `plan.run.get`, which the ledger's bounds keep under one frame; a card whose details cannot be read still shows the run with Stop; a plan run records at most 400 moves and refuses one that changes nothing; `plan.get` and `plan.list` give the latest 20 versions and runs (fifth independent review) | the engine's `the_largest_plan_run_shown_fits_one_frame`, `apps/engine/tests/plans.rs` (`plan detail`), window test t65 |
| A tool server removed and added again under the same name, or a tool re-reviewed, gives a plan step another tool under the same id (fourth independent review) | A step's recorded tool binds its version (an MCP tool's reviewed digest), class, egress and the account or server it acts on with its destination; any change holds the step; the confirmation says which request leaves this computer, and for where; an MCP tool acts only on its own server by id as well as by address, so neither a run nor an old grant naming the removed server reaches the new one (fifth independent review) | the engine's `a_step_tool_with_another_version_class_server_or_destination_is_a_change`; `crates/delego-tools/tests/mcp.rs` (`a_tool_acts_only_on_its_own_server_by_id_*`) |
| A tool re-reviewed as another (a new digest, a higher class) is still covered by a standing permission made for it before (sixth independent review, 29 Nov 2026) | Approving a tool again as another, refusing it, or removing its server ends its grants in the same transaction, named in the review's event; the confirmation of the tool says so | `crates/delego-ledger/tests/toolservers.rs` (`a_tools_grants_end_when_*`), the shell's `a_tools_approval_shows_*` |
| An approval asked before its tool was approved again as another makes a standing permission for the tool as it is now (seventh independent review, 30 Nov 2026) | The review (or refusal, or removal) withdraws the approvals still waiting about that tool; Core makes a grant only while the tool's version, class and egress are those the approval asked about | `apps/engine/tests/toolservers.rs` (`an_approval_asked_before_its_tool_was_approved_again_*`, `an_approval_whose_tool_changed_while_it_waited_*`), the engine's `a_grant_is_made_only_for_the_tool_*`, `crates/delego-ledger/tests/dispatch.rs` (`refusing_a_tool_or_removing_its_server_withdraws_only_*`) |
| A tool that changed or vanished meets an operation that already exists: the model is told nothing was done about a call that may have happened, or an approved operation stays open (sixth independent review) | A refusal that depends on when it is asked never rewrites the step's operation: one that may have run keeps its outcome (UNKNOWN stays for the person), one waiting to run is closed as DENIED (TOOL_CHANGED, with the refusal itself in its event) and its approval leaves the queue; a store that cannot be read refuses nothing, nor makes a tool server's tool look gone (the run is not driven until it reads again, after pauses that grow; a cancelled run is still closed; Core refuses a request that needs the tools rather than reading them as none); only a step with no operation is refused, recorded with what the model is told, and a later drive tells it the same without sending the call | `crates/delego-tools/tests/dispatcher.rs` (`a_tool_that_changed_*`, `a_refused_call_is_recorded_*`, `a_waiting_operation_whose_tool_is_gone_*`, `a_storage_error_leaves_a_waiting_operation_*`), `crates/delego-tools/tests/builtin.rs` (`a_storage_error_while_checking_a_call_*`), `apps/engine/tests/toolservers.rs` (`a_run_is_not_driven_while_the_approved_tools_*`, `a_cancelled_run_closes_while_the_approved_tools_*`, `a_routine_using_a_tool_servers_tool_is_not_held_*`, `only_what_narrows_works_while_the_approved_tools_*`), `apps/engine/tests/routines.rs` (`a_store_that_cannot_be_read_when_a_routine_is_due_*`, `a_firing_whose_task_meets_an_internal_error_*`, `a_late_firing_whose_agent_cannot_be_read_for_long_*`, `a_firing_whose_agent_cannot_be_read_through_its_window_*`, `an_inbox_that_cannot_be_listed_waits_*`, `a_firing_decided_again_then_missed_*`, `a_routine_without_tool_server_tools_fires_*`, `a_retry_first_seen_long_after_its_time_*`, `a_retry_is_never_made_more_than_an_hour_after_its_time`, `a_retry_whose_agent_changed_holds_the_routine_at_once`), `crates/delego-ledger/tests/routines.rs` (`a_retry_given_up_keeps_its_reason_*`, `a_retry_of_a_version_not_enabled_*`), `crates/delego-runtime/tests/engine.rs` (`a_call_refused_at_one_drive_*`) |
| A model's text (a key it chose) reaches the plan's card as Delego's words, through a failed check's reason (fourth independent review) | A step's failure reason is written in Delego's words only; the check's problems stay with the step's task | `apps/engine/tests/plans.rs` (`a_failed_check_is_told_in_delegos_words_*`) |
| Path traversal or reparse point | File ids, canonical checks; tool file names (`inbox.read`, `artifact.write`) through the path rules; `skill.read` answers only a file its run pinned, by SHA-256, from the stored package (M5 T5.13) | Q4, `apps/engine/tests/library.rs` |
| A model reads another workspace or a higher data class through a tool | The dispatcher gives tools the run's workspace and data class; retrieval puts the scope inside the query | T2.13, T2.14 tests |
| Malicious dependency | Lockfiles, cargo-deny, cargo-audit, review | CI |
