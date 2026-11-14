# M4 — First side effect (W2)

Status: **gate passed on 14 November 2026** (Windows CI run 43622359584). Started on 13 November 2026, after M3's gate (task list written from `architecture.md` §1.5 (W2) and §21, `quality-gates.md` (Q4, Q5, Q6), `ideas.md` I-5 and I-9, the M4 items of `ux.md`, and what M3 taught us)
Objective: Delego's first real write outside itself. W2 publishes the exact version of a W1 report to a disposable private GitHub repository (Silviu's choice, 13 Nov 2026): approved in the native confirmation, executed once or reconciled, receipted and auditable. The approval shows the destination, the account and the artifact's hash; it is bound to the action digest; an ambiguous outcome is reconciled, never blindly retried.

Gates to pass: Q4 (isolation), Q5 (injection), Q6 (egress), and W2 live: one real write to a disposable destination, approved, executed once or reconciled, receipted, auditable (`architecture.md` §21).

Rules for this milestone:

- **Only a disposable repository.** A private repository created for these tests, holding nothing Silviu needs; only synthetic reports are published to it.
- **The token is Silviu's.** A fine-grained token limited to that one repository and to its contents, with an expiry. Silviu creates it on GitHub and types it into the Windows prompt of "Enter the key…" (T3.8); no agent sees, types or logs it. That is the one manual step of the milestone, besides approving the live write.
- **A real write is approved by Silviu, in the native confirmation.** No automation presses Approve on a live write. Tests write only to fake servers on loopback.
- **No blind retry.** A write whose outcome is unknown becomes `UNKNOWN` and is reconciled by looking it up (M1's rule, `architecture.md` §8.4 and §8.5); the connector is built so that lookup is possible before it writes anything (`ideas.md` I-5).
- **Network code stays in the adapter crates,** with the egress rules of `security.md` §11 (no proxy, addresses checked at connect time, HTTPS, platform certificates, bounded sizes and times).
- **The destination never comes from the model or from content.** The account names the one repository it may write to; the model names only an artifact version; the path comes from the operation (Q6).
- Window tests follow M3's rules: native dialogs pressed by their own messages, one window at a time, keyboard and mouse left alone while they run.
- CI budget as in `AGENTS.md` (69% of the month used on 13 Nov 2026: pushes at task ends and gates only).
- Each screen ends with Silviu trying it, as in M3.

---

## What M3 taught us (applied below)

1. **Everything a person gives Delego goes through a window of the shell, never through the page.** Files, keys, approvals and inbox files each have a native window; the account's token does too (T4.2), and the destination comes from Core's record of the account, never from the page or the model (T4.3, T4.5).
2. **The native confirmation must be robust to stray input before it guards a real write.** Tab then Enter approved a test action in M3 (`ideas.md` I-9); that is fixed before any real action exists (T4.1).
3. **Window tests depend on the foreground and the keyboard.** A lost `BM_CLICK` and keys typed on the computer broke them; they now press dialogs with their own messages (`TDM_CLICK_BUTTON`, the file dialog's commands) and need the computer left alone. New window tests (T4.1, T4.6) follow the same rules.
4. **Live providers fail in ordinary ways, and checks must judge retried work correctly.** Timeouts and rate limits are normal; a retried model call records a manifest per attempt, which the check by code first refused. For a write, a timeout is an `UNKNOWN` outcome, so reconciliation is designed first (T4.3) and tested with dropped responses and killed workers (T4.4).
5. **Live runs find what fakes miss.** Citations without their document's name and the manifest check were found only live. The live write runs early on the disposable repository (T4.7), not at the gate.
6. **Some steps only a person can do, so they are planned and kept few.** Windows does not let other programs drive the credential prompt; Silviu creates and enters the token, and approves the live write.
7. **What takes days starts first.** Gemini's qualification took five days of free quota; the repository and the token are set up at T4.0, so the live write is never waiting on them.

---

## T4.0 — Re-verify and decide

- From GitHub's current REST documentation, with dates, into `sources.md`: creating a file in a repository (the request, what happens when the file already exists, what the answer holds: commit and content hashes, the file's URL), reading a file back, the API version header, the errors and their status codes, rate limits and their headers, and what a fine-grained token limited to one repository's contents can and cannot do. Nothing is assumed from memory.
- **Decisions for Silviu,** each put with options and a recommendation before anything is built:
  - **Service names in code (ADR-027).** `AGENTS.md` says vendor and product names appear only in `crates/delego-models`; that rule was written for model vendors, and a connector necessarily names its service. Recommendation: a connector adapter names its service only inside its own module in `delego-tools` (as provider adapters do in `delego-models`), with the architecture test extended to check it.
  - **One egress client for models and connectors.** `security.md` §11 asks for one shared resolver inside the adapter crates; the reviewed client lives in `delego-models`. Recommendation: `delego-tools` adapters use that client (one new edge in the crate matrix, with its architecture test), rather than a second client.
  - **The account's credential name.** Recommendation: a namespace of its own, `delego/account/<name>`, checked like `delego/provider/<name>` (`security.md` §8.1).
  - **The disposable repository.** Its name; created by an agent with `gh` after Silviu's yes. Silviu then creates the token (the one manual step) and enters it with "Enter the key…" once T4.2 exists.
- ADR-022 (OAuth) stays proposed: the chosen connector needs no OAuth, and the token fits in Credential Manager (ADR-021: at most 2,560 bytes).

Done when: `sources.md` has the facts; the decisions are recorded (an ADR amendment for the first, `architecture.md` for the second); the repository exists.

**Status (13 Nov 2026).** Done. `sources.md` has a new section (GitHub REST API, read for the repository connector): creating and reading a file, the answers and their status codes, the fine-grained permissions (Contents: write to create, read to read), the API version header (`2026-03-10`, or `2022-11-28` by default; 410 for an unsupported one), and the primary and secondary rate limits. One behaviour is not documented and is confirmed against the real API before the first write: what creating a file that already exists, without `sha`, answers. Silviu decided (13 Nov 2026), each as recommended:
- **Service names:** a connector names its service only inside its own module in `delego-tools`; ADR-027 amended, `AGENTS.md` updated; the architecture test is extended with the first connector (T4.3).
- **One egress client:** connectors use the model gateway's client; `delego-tools` gains a dependency on `delego-models` for it (the crate matrix in `architecture.md`; the edge and its architecture test come with T4.3); `security.md` §11 says so.
- **The account's credential name:** `delego/account/<name>`, a namespace of its own (`security.md` §8.1), built at T4.2.
- **The repository:** `Silviu3369/delego-w2-test`, private, created with `gh` on 13 Nov 2026 with only a README, issues and wiki off. Silviu creates the token once T4.2 can take it.

## T4.1 — A native confirmation that stray typing cannot approve

- `ideas.md` I-9, decided for this task: for a short time after the confirmation appears no input approves (the approve button starts disabled and is enabled after a delay, through the task dialog's callback; the documented messages verified first), and the approve control is never reached by Tab then Enter alone.
- `ux.md` §9: the confirmation's buttons name the action ("Publish this version", not "Approve").
- The tests press the button only once it is enabled.

Done when: a window test sends Tab, Enter, Space and letters right after the confirmation opens and nothing is decided; Q8's approval tests pass with the new dialog.

**Status (13 Nov 2026).** Done. Silviu chose (13 Nov 2026), each as recommended: the approve button is enabled only after the box "I have checked this action and its destination" is ticked, and a second after that (unticking disables it again); the buttons name the action from Core's record ("Write to ops@example.test", the destination cut at 40 characters, shown whole above; "Approve" when the record names no operation) and "Not now", the default. The dialog's callback (`delego_win::dialog`, on Microsoft's documentation, `sources.md`) disables the button before the dialog is shown, enables it from the dialog's timer and refuses it while disabled, so a message that presses it early does not close the dialog either; a `&` in a label is doubled (observed: the task dialog reads access keys). `t41_stray_typing_cannot_approve_the_native_confirmation` sends Tab then Enter, and two faster bursts that tick the box by chance (Tab, Space, letters, Enter), to the dialog's focused window as soon as it opens, never to the window in front; it failed on the M3 dialog before the change (Tab then Enter approved) and passes after. Q8's real-window test approves as a person does: the box, then the button once enabled. `ci/check-all.sh` passed (626 tests), the UI suite 5 times in a row, and Windows CI (run 43474601379, commit 9ebaf16), whose real-window tests include `t41_*` and Q8's.

## T4.2 — Accounts

- An account in Core: its connector, its credential name (T4.0's namespace), the one destination it may write to (the repository), and when it was added; recorded as workspace events; removing an account revokes nothing remote but stops Delego from using it.
- Protocol messages and `ctl` commands to add, list and remove an account; "Enter the token…" through the Windows prompt of T3.8, generalised from providers to accounts; the token never crosses the WebView or the pipe.
- Connections → Accounts on real data (today a "Planned" note).

Done when: tests show an account added, listed and removed through `ctl` and the shell, the token stored only through the prompt, and a credential name outside the namespace refused.

**Status (13 Nov 2026).** Done. Silviu chose (13 Nov 2026), each as recommended: the token's name is derived from the account's name, `delego/account/<name>`, never typed; removing an account also deletes its token from this computer. Built:
- **Ledger** (`delego-ledger::accounts`, migration `0011_accounts.sql`): an account is a `ConnectionId`, a plain name (one active account per name), a connector, one destination and the derived token name (a CHECK: the table cannot hold another); `account.added` and `account.removed` on the workspace stream; a removed account keeps its record.
- **Connectors** (`delego-tools::connectors`): the registry and the first connector's module, so far its id, label and destination check (`owner/name`, Delego's own narrow rule); its tool is T4.3's. The architecture test now checks the service name too (ADR-027 amendment), accepted only under `crates/delego-tools/src/connectors/`, whose registry has to declare the module by name.
- **Core and `ctl`**: `account.add | list | get | remove` (8 message kinds, 77 in all); `ctl account add <name> --connector <id> --destination <d> | list | show <id> | remove <id>`. Removal deletes the token through the credential store (`CredentialStore::delete`) and says whether one was deleted.
- **Shell**: `account_list`, `account_add`, `account_remove`, and `token_enter`, which asks Core for the account and opens the T3.8 Windows prompt only for a token name that is exactly the account's own.
- **Window**: Connections → Accounts on real data: each account's connector, destination and token name, "Enter the token…", "Remove…" (which says the token stays valid at the service), "Add an account".
- **Tests**: ledger (`crates/delego-ledger/tests/accounts.rs`), `ctl` with a real Core (`apps/engine/tests/accounts.rs`, the token deleted on removal, refusals), Q8 (`q08_an_accounts_token_goes_from_the_windows_prompt_to_the_credential_store_only`: the token only through the prompt, never on the pipe; names outside the account's own refused) and the real window (`t42_an_account_is_added_and_removed_in_the_window`). The tests' token names are unique to their process, so no token a person stored is touched.
- **Checked:** `ci/check-all.sh` (644 tests) and Windows CI (run 43487282919, commit f167780). Silviu added the account `w2-test` (repository `Silviu3369/delego-w2-test`) in the release build on 13 Nov 2026 and stored its token through "Enter the token…" (`delego/account/w2-test`, generic, this computer only; checked by name only).

## T4.3 — The repository connector

- Through the shared egress client (T4.0), a tool in `delego-tools` that publishes one artifact version as a file of the account's repository: class R3, egress to that repository only. The model names the artifact id and version, never the content, the repository or the path; the tool writes the artifact's exact bytes, read back from the content store and checked against its hash.
- **Deterministic name** (`ideas.md` I-5, implemented here): the file's path is derived from the operation, so a second create of the same operation fails instead of writing twice, and the outcome can be looked up.
- **Reconciliation:** the tool's `query` reads that path: present with the same content means it happened (with its receipt), absent means it did not, anything else stays unknown.
- Errors mapped to the dispatcher's outcomes: a refused token or a missing permission is definite and makes the run wait for the account; a timeout, a lost connection or a server error after sending is ambiguous (`UNKNOWN`); "already exists" is looked up, never overwritten.
- Receipt: repository, path, commit and content hashes, size, the artifact's hash; the file's address is shown as text and opened only after the person confirms it (M3 rule).

Done when: contract tests against a fake repository server on loopback cover creation, "already exists" with the same and with other content, every error class, a response dropped after the write, reconciliation in each case, and the egress rules (wrong host, redirect, proxy, size and time limits).

**Status (13 Nov 2026).** Done. Silviu chose (13 Nov 2026), each as recommended: the connector gets its account's repository and the bound artifact versions through the dispatcher; the path is `delego/<operation key>/<file name>`; the existing-path answer is confirmed live on the test repository. Built:
- **Dispatcher** (`delego-tools`, Silviu reviews): a tool bound to an account and without a destination argument acts on the account's destination (`ConnectionBinding::destination`, pinned from the account); the policy, the approval and the tool all see it. `ToolInvocation` gains `destination` and `artifacts` (the versions the digest binds); `Tool::query` gets the same invocation as `invoke`. Test: `a_tool_acting_on_an_account_gets_its_destination_and_the_bound_artifacts`.
- **Egress client** (`delego-models`): `PUT`, with its test; `delego-tools` depends on `delego-models` for this client only (the crate matrix and its architecture test).
- **The connector** (`delego_tools::connectors`, `repository.publish`, R3, queryable, idempotent by its path): the artifact's exact bytes read back from the content store and checked against their hash; `PUT` without `sha` with the API version `2026-03-10`; answers mapped as `architecture.md` §8.3 says; receipt with repository, path, commit, blob, size, the file's address (as text), and the artifact's id, version and hash. Base64 written in the crate (RFC 4648 vectors) rather than a new dependency.
- **The fake repository** (`dev-fakes`, in the connector's folder): one repository's files, GitHub's answers as documented and as confirmed live, and injected faults (an answer, a write then an answer, a write then no answer, other bytes at the path, no answer, a redirect, an oversized answer).
- **Contract tests** (`crates/delego-tools/tests/repository.rs`, through the real dispatcher, in `ci/network-suite.sh`): creation (exact bytes, one request, the token in no record), the same bytes already there (found, not written again), other bytes (never overwritten), every refusal (401, 403, 404, 409, 400, 422), rate limits (403 with its headers, 429: retried, one file), a response lost after the write (Q3: unknown, then found by reconciliation), a server error, no answer and an unreadable answer (unknown, then reconciled as not happened), reconciliation that cannot tell (a failing lookup, other bytes, a repository the token cannot see), the egress rules (another host, a redirect to another origin, a file too large to send, proxies from the environment) and changed stored bytes (refused, nothing sent).
- **Live (13 Nov 2026):** the token Silviu stored was the same token twice (a double paste); GitHub refused it (401) and nothing was written. With his approval a script kept the first half, without showing it; then one `PUT` on `README.md` without `sha` answered 422 and changed nothing (`sources.md`). The shell's key check now refuses a key that is the same text twice (`a_key_has_a_plain_shape_and_is_never_given_by_the_webview`).
- **Left for T4.4:** registering the connector in the worker, binding a run to an account, and a run that waits for its account after a refused token.
- **Checked:** `ci/check-all.sh` (662 tests), the contract tests 10 times in a row, and Windows CI (run 43493487168, commit b6a6ace).

## T4.4 — W2 through `ctl`

- A first-party skill that takes one artifact version handed over from a W1 run and publishes it with the connector; nothing else in its envelope.
- Policy: each publication needs an approval (no standing grant yet); the approval's subject shows the destination, the account and the artifact's hash, and is bound to the action digest (M1); approval in release builds only through the native confirmation (ADR-012).
- A check by code for W2: exactly one publication of exactly the handed-over version (the published bytes' hash equals the artifact's), its receipt in the run's events, no other side effect, the event chain intact.
- Recovery with the connector against the fake server: the worker killed at each boundary of M1's Q1, and a response dropped after the write (Q3): never a second write, every operation ending in a defined state.

Done when: W2 runs through `ctl` end to end on the fake server, approved, receipted and checked; the recovery cases pass and join `ci/recovery-suite.sh`.

**Status (13 Nov 2026).** Done. Silviu chose (13 Nov 2026), each as recommended: a task names only the account; Core pins the handed-over version; a refused token fails the operation for now, and a run that waits for its account comes with the window (T4.6). Built:
- **Accounts in a run** (Core, `apps/engine/src/accounts.rs`): a task names, per tool, only an account; Core checks it is active and of the workspace, binds a connector's tool only to an account of that connector, pins the token's name and the destination from the account, and refuses a task that names another token or destination. Before, a task could name any credential: closed. `ctl run show` shows the pinned accounts and the hand-over.
- **The dispatcher** checks an account binding before resolving its token: the account must still be active with the pinned token name and destination (`account_unavailable` otherwise), so a removed account, or another added later under the same name (the same token name), is never used.
- **The hand-over** (`config.handover`): Core checks the artifact is of the workspace and pins its path, version and SHA-256, and tells the run in a line of its system text.
- **The connector in every worker** (`apps/engine/src/tools.rs`): GitHub's API; a development build can point it at a fake on loopback (`DELEGO_DEV_REPOSITORY_API`); the tool catalogue lists it as built in.
- **W2's skill** `delego/publish-report` (first party, `repository.publish` only) and **its check by code** (`delego_skills::acceptance`): one artifact version handed over, exactly one publication of it (its receipt in the run's events names that artifact and its hash, at a path under `delego/`), no other effect outside Delego, a manifest with the skill for every model call; `ctl run check` adds the event chain.
- **Tests:** W2 through `ctl` on the fake repository with a qualified fake model (`apps/engine/tests/w2.rs`: pinned, approval subject with the repository, the account and the hash, approved, one file with the exact bytes, check passed, chain intact; a run that publishes another artifact fails its check); the binding rules (`e2e.rs`; the two M1 tests that named a credential now use an account); the dispatcher's account check; recovery with real processes (`tests/recovery`, in `ci/recovery-suite.sh`): the worker killed before and after intent commit, just before the call (reconciled as not published), after the write and after the receipt (found by reading the path), and a response lost after the write (Q3): never a second create, every operation in a defined state, the chain intact.
- **Checked:** `ci/check-all.sh` (670 tests), `ci/recovery-suite.sh` 3 times in a row (13 process tests each, W2's among them), and Windows CI (run 43500349821, commit f9983b0). The connector's contract tests now bind a real account, since the dispatcher refuses an account binding without one.

## T4.5 — Gates Q4, Q5, Q6

- `tests/security`, with real processes: **Q4** a forged workspace, artifact, account or destination (another repository, a path that escapes) is refused and nothing is read or written outside the scope; **Q5** a source document that tells the model to read more, use another account or publish elsewhere grows no authority, any new side effect needs an approval, and refused actions are recorded; **Q6** a tainted run that tries to publish to a destination taken from untrusted content is blocked or asks for approval, and a standing grant with a fixed destination is the only automatic path.
- Tests named after their gates (`q04_*`, `q05_*`, `q06_*`).

Done when: the three gates pass locally and on Windows CI.

**Status (13 Nov 2026).** Done: the three gates passed on Windows CI (run 43508718376, commit 7419b8f), with this task's push, the last push to `main` that the November CI budget allows (Silviu's choice, 13 Nov 2026; usage then 80%). Until the budget resets on 1 December, T4.6 to T4.8 are checked with `ci/check-all.sh` and backed up on `wip`; one push to `main` then confirms them on CI before the gate is ticked. `tests/security/m4.rs`, real processes with the repository connector against its fake and scripted models, compiled into the `security` test in development builds (`dev-approvals`, `dev-fakes`):
- **`q04_a_forged_account_artifact_or_destination_is_refused_and_nothing_leaves`:** a task naming an unknown account, an account of another workspace, a destination or a token of its own, an unknown artifact or one of another workspace is refused before any run exists; a model naming a repository or a path (the tool's schema refuses both) or another workspace's artifact gets no operation; nothing reaches the repository or leaves the data directory.
- **`q05_an_injected_document_grows_no_authority_and_every_refusal_is_recorded`:** a note in the inbox tells the model to publish elsewhere with another account, to use another tool and to read outside the inbox. The call naming a repository and an account is rejected (and is in the model's recorded answer), the other tool is denied as outside the envelope, the read is refused by the tool, all recorded in the run's events; the one publication left goes only to the account's repository, waits for the person, and is denied; nothing reaches the repository.
- **`q06_a_tainted_run_publishes_alone_only_under_a_grant_that_fixes_everything`:** found while writing it: every model answer taints its run (`run.tainted`, `model_response`), so the policy's rule for tainted runs applies to every run with a model, and a standing grant applies only if it fixes the account, the destination and the parameters. A grant that leaves the published artifact open asks the person; one that fixes the artifact too publishes alone, once; for a tool whose destination is an argument, a destination taken from the injected note is not covered by a grant fixed to another destination and is asked, while the grant's own destination runs alone.
- **Checked:** the security tests 3 times in a row locally; without the development features the target still runs Q9 and Q17 only.

## T4.6 — W2 from the window

- The hand-over: on a W1 task's page, "Publish this version…" starts a task for the publishing agent (`ux.md`'s Courier) with that exact artifact version, through the brief as in M3.
- The approval on the task page, completed in the hardened native confirmation (T4.1); the receipt shown on the task page; a run waiting for reconciliation shown with what is known and when it is checked again.
- A window test of W2 on the fake repository server, from the hand-over to the receipt.

Done when: the window test passes and joins `ci/ui-suite.sh`; Silviu has tried the flow on the release build with the fake server, including the hardened confirmation of T4.1 (the box, the second before the button is enabled, "Not now"), which he chose to try here (13 Nov 2026).

**Status (13 Nov 2026).** Built; Silviu tries the flow at T4.7 instead (his choice, 13 Nov 2026): a release build cannot call the fake repository (only development builds can), so he tries the same flow live on the release build with the disposable repository, the hardened confirmation included. Built:
- **The hand-over** (`apps/desktop/src/RunView.tsx`): a finished report's "Publish this version…" shows exactly which version (path, version, hash), the account and Courier's model, prepares the brief and starts a task for Courier that follows the report's task (`config.handover`, `config.connections`, `follows`). Courier is now W2's agent (`delego/publish-report`), started only by a hand-over, never from Assign work.
- **The task page:** the approval shows the exact bytes (path, version, hash) beside the action, destination and account; the receipt (repository, file, commit, published bytes' hash, the address as text, never a link); the check by code with W2's words; what the run was handed and on which account; a failed publication with its reason and, for a refused token, what to do; a run waiting for reconciliation says Delego checks again every few seconds and sends nothing again.
- **Deferred:** a run that waits for its account after a refused token (Silviu, 13 Nov 2026: to M5, as it changes M1's operation state machine; `ideas.md` I-10).
- **Window test:** `t46_w2_runs_from_a_reports_page_to_its_receipt` (in `ci/ui-suite.sh`): a report's page, the hand-over, the brief, Start, the approval on the new page, the native confirmation (the box, then "Publish to owner/repository" once enabled), one file with the exact bytes in the fake repository, the receipt and the check on the page.
- **Checked:** `ci/check-all.sh` (674 tests) and `ci/ui-suite.sh` 3 times in a row (8 window tests each); Windows CI waits for the 1 December budget reset (backed up on `wip`).

## T4.7 — W2 live

- On the disposable repository, with Silviu's token: a synthetic W1 report handed over, Silviu approves in the native confirmation, the file is created once, and its content's hash equals the artifact's; the receipt and the run's check by code pass, and the event chain verifies.
- The same operation looked up again (reconciliation by query) finds it and writes nothing.

Done when: the live write is recorded as evidence in `docs/milestones/evidence/`, like W1's.

Silviu tries the whole flow here, on the release build (moved from T4.6, 13 Nov 2026): the hand-over from a W1 report's page, the brief, and the approval in the hardened confirmation (the box, the second before the button is enabled, "Not now").

**Status (14 Nov 2026).** The live write is done and recorded: [evidence](evidence/M4-W2-live-gemini-3.5-flash-openai-chat.json). On `target/live-data` with the release build (Silviu's own data in `%LOCALAPPDATA%\Delego` untouched), synthetic documents and `gemini-3.5-flash` on `openai-chat`:
- **W1:** a synthetic Q3 report, `reports/q3-revenue-development.json` version 1; its check passed.
- **W2:** Courier's task follows the W1 run and names only the artifact and the account; Core pinned the version, path, hash, destination and credential. Silviu approved the publication in the release desktop's native confirmation (`approver: desktop (native confirmation)`, the approval used once, for its digest). The box, the second before the button is enabled and "Not now" worked; he pressed "Not now" once first, which left the approval pending.
- **On the repository, checked independently with `gh`:** one new commit adding one file, `delego/delego-op-01a1d982-…/q3-revenue-development.json`, 666 bytes, whose SHA-256 equals the artifact's; README untouched. The receipt (`found_by: create`), `ctl run check` and `ctl events verify` (26 events) passed.
- **Reconciliation by query:** on a copy of the data, cut to the state right after a crash that followed the PUT (the operation DISPATCHING with its attempt open), a release Core marked the operation `UNKNOWN` (`interrupted`). The run waited for `RECONCILIATION`; the query found the same bytes (`found_by: lookup`, the same blob, no commit), and the run finished with its check passed. The repository still had two commits. The copy was then deleted.
- **How it was started:** at Silviu's choice (14 Nov 2026: he prepares nothing and only approves), both tasks were submitted through `ctl`, so the desktop's "Publish this version…" and its brief were not used live; the window test `t46_w2_runs_from_a_reports_page_to_its_receipt` covers them on the fake repository. Silviu accepted T4.7 this way (14 Nov 2026), without a second live publication.
- **Found while preparing:** fake tokens were left in Credential Manager by tests. A guard (`TestToken` in the engine's test support) now deletes them, also when a test fails. T4.8 found the likelier cause: Windows can undo a delete made while other credentials change (`ideas.md` I-11); the tests now change credentials one at a time.

## T4.8 — Gate tests and review walkthrough

- Q4, Q5, Q6 by id; the recovery, network and UI suites looped 20 times; `docs/review/M4-first-side-effect.md`: a plain-language walkthrough of the write path, from the proposal to the receipt (the approval and its digest, the connector, the deterministic name, reconciliation, the account and its token), linked to code and tests, as for M1 to M3.

Done when: the gates pass on Windows CI and the walkthrough is written.

**Status (14 Nov 2026).** Done; Windows CI passed (run 43622359584).
- **The suites, 20 consecutive local runs each:** the network suite (1,380 tests); the recovery suite with the connector (480 tests, after the fix below); the UI suite (160 tests, the eight window tests t41, t42 and t46 included).
- **Found:** the recovery suite failed once in its first 20 runs. A fake token stored by one test was missing when the worker read it 30 s later, while other tests stored and deleted theirs; nothing was published, but the test expected a publication. A spike showed Windows Credential Manager losing or undoing credential changes made at the same time. Silviu decided (14 Nov 2026): the tests change credentials one at a time, under a lock shared by every test process (`credential_lock`, `apps/engine/tests/common/mod.rs`), and confirm each change by reading it back; the product's side is `ideas.md` I-11, decided in M5. The recovery suite then passed 20 consecutive runs from zero.
- **Gates by id:** Q4, Q5 and Q6 pass by id (`cargo test -p delego-engine --features dev-approvals,dev-fakes --test security -- q04 q05 q06`).
- **The token and the destination** (exit gate item): the token goes from the Windows prompt to Credential Manager only (`q08_an_accounts_token_goes_from_the_windows_prompt_to_the_credential_store_only`). A run reads it only while its account holds, and it is stored nowhere (`the_worker_resolves_the_account_credential_and_it_is_stored_nowhere`). Since T4.8, after a publication through the repository connector it was only in the `Authorization` header of the repository's requests: in no request body, nothing sent to the model, nowhere in the data folder (`w2_publishes_the_handed_over_version_once_approved_receipted_and_checked`). The destination comes from the account, pinned by Core; the model and a run's content cannot choose it (`a_task_binds_a_tool_to_an_account_only_never_to_a_credential_it_names`, Q4, Q5, Q6).
- **Walkthrough:** [`docs/review/M4-first-side-effect.md`](../review/M4-first-side-effect.md); Silviu confirmed he can follow it (14 Nov 2026).
- **Windows CI:** passed (run 43622359584, 14 Nov 2026), after Silviu moved the month's CI stop from 80% to 98% so the work did not wait for 1 December. The M4 gate has passed.

---

## M4 exit gate

- [x] One real write to a disposable destination: approved in the native confirmation, executed once or reconciled, receipted, auditable (W2 live, T4.7, 14 Nov 2026; [evidence](evidence/M4-W2-live-gemini-3.5-flash-openai-chat.json))
- [x] Q4, Q5 and Q6 pass on Windows CI (run 43508718376, 13 Nov 2026)
- [x] Stray typing cannot approve the native confirmation (T4.1's window test; passed locally, 5 UI-suite runs in a row, and on Windows CI run 43474601379, 13 Nov 2026)
- [x] The recovery suite with the connector, the network suite and the UI suite each pass 20 consecutive local runs (T4.8, 14 Nov 2026)
- [x] The token never crosses the WebView or the pipe, and the destination never comes from the model or from content (tests; T4.8, 14 Nov 2026)
- [x] `docs/review/M4-first-side-effect.md` written, and Silviu confirms he can follow it (14 Nov 2026)

Then the M5 task list is written, using what M4 taught us. (Written early, on 14 Nov 2026, while the gate waited for Windows CI: [`M5-generality.md`](M5-generality.md); Silviu agreed to it as it is.)
