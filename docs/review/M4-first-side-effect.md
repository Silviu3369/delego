# M4 review walkthrough: the first side effect

For Silviu, as for M1 to M3. It explains in plain language, in the order things happen, how Delego publishes a report version to a repository: who says where it goes, what you approve and why that approval cannot be reused, how the token reaches the service and nowhere else, how the file's name is chosen, and what happens when the answer is lost. Every rule links to the code that enforces it and to the tests that prove it. Line numbers are those of 14 November 2026; the names stay valid if they move.

Read it with the code open. What to read yourself: `crates/delego-tools/src/dispatcher.rs` (the write path, steps 2 to 13), `crates/delego-tools/src/connectors/github/mod.rs` (the only code that talks to the service), `apps/engine/src/accounts.rs` (what Core fixes before a run starts), `crates/delego-policy/src/lib.rs` (when a write needs you) and `crates/delego-win/src/dialog.rs` (the confirmation stray typing cannot press).

---

## 1. The words

- **Account**: a named way to reach one destination with one connector, for example `w2-test`, a GitHub repository connector, `Silviu3369/delego-w2-test`. Kept in Core's database (`accounts`), never with its token.
- **Token**: the account's secret, kept only in Windows Credential Manager under `delego/account/<the account's name>`.
- **Connector**: the code for one service (here GitHub's repository API). It is the only place that service is named (§10). Its one tool is `repository.publish`, class **R3** (an external side effect).
- **Destination**: where the action goes, here the repository. It comes from the account, never from the model or from what a run read.
- **Operation**: Delego's durable record of one intended action, written before anything is sent. Its **idempotency key** (`delego-op-<operation id>`) names the action for its whole life.
- **Digest**: the fingerprint of exactly what an approval allows: the tool and its version, the account, the arguments, and the hashes of the bytes sent. An approval is valid only for its digest, once (M1).
- **Receipt**: what the service answered, kept with the operation: repository, file, commit, the published bytes' hash.
- **UNKNOWN** and **reconciliation**: when Delego cannot know whether the write happened (the answer was lost), the operation is UNKNOWN and is never sent again blindly. Reconciliation asks the service whether it happened.
- **Taint**: a run that has read something not written by you, a model's answer included, is tainted. Text it read cannot widen what it may do (security.md §3).
- **Hand-over**: a task that gives one exact artifact version (here a W1 report) to another agent (Courier).

---

## 2. The whole path at a glance

```text
W1 report, version 1 (an artifact, its bytes hashed)
  -> hand-over task: names an artifact id and an account id, nothing else
  -> Core pins: the version, path and hash; the account's token name and repository   (§3)
  -> the model proposes repository.publish {"artifact": "<id>"}                         (§4)
  -> dispatcher: check and digest -> operation PROPOSED, committed                      (§4)
  -> policy: R3 needs authority -> approval asked, for this digest                      (§5)
  -> you: the native confirmation (box, one second, "Publish to <repository>")          (§6)
  -> dispatcher: approval consumed, attempt opened, operation DISPATCHING, committed
  -> token read now, only if the account still holds                                    (§7)
  -> connector: PUT delego/<idempotency key>/<file name>, the stored bytes              (§7)
  -> receipt stored, operation SUCCEEDED; the run's check by code                       (§8)
     an answer lost on the way -> UNKNOWN -> reconciliation by reading the path back    (§9)
```

---

## 3. Before the run: the account, its token, and what Core pins

**An account is added with a name, a connector and a destination; its token's name follows from its name.** [`add_account`](../../crates/delego-ledger/src/accounts.rs#L101) checks the name ([`check_account_name`](../../crates/delego-ledger/src/accounts.rs#L51)), and the connector checks the destination: for the repository connector, `owner/name` by Delego's own narrow rule ([`check_repository`](../../crates/delego-tools/src/connectors/github/mod.rs#L73)), refused rather than corrected, so what you see is what is written to. The token's name is [`account_credential_ref`](../../crates/delego-ledger/src/accounts.rs#L67), `delego/account/<name>`, and the database itself refuses any other (`CHECK (credential_ref = 'delego/account/' || name)`, [`0011_accounts.sql`](../../migrations/0011_accounts.sql#L22)). Adding and removing are workspace events. Removing an account also deletes its token from Credential Manager ([`remove`](../../apps/engine/src/accounts.rs#L127)).
Tests: `crates/delego-ledger/tests/accounts.rs` (`an_account_is_added_listed_and_recorded_as_an_event`, `a_token_name_outside_the_account_namespace_cannot_be_stored`, …), `apps/engine/tests/accounts.rs` (through `ctl`), and with the real window `t42_an_account_is_added_and_removed_in_the_window` (`tests/integration/main.rs`, line 1170).

**The token goes from the Windows prompt to Credential Manager, and nowhere else.** "Enter the token…" sends `token_enter` with the account's id only. The shell asks Core for the account's record, accepts it only if its token name is `delego/account/<its name>`, shows the Windows credential prompt naming the account, the connector and the repository, checks the token's shape ([`check_key_shape`](../../crates/delego-client/src/shell.rs#L940), which since 13 November also refuses a token pasted twice, as happened once), and stores it ([`enter_token`](../../crates/delego-client/src/shell.rs#L1102)). The token crosses neither the WebView nor the pipe.
Tests: `q08_an_accounts_token_goes_from_the_windows_prompt_to_the_credential_store_only` (`apps/desktop/src-tauri/tests/q08_command_surface.rs`, line 1079: the only message to Core is `account.get`, and none contains the token) and `a_key_has_a_plain_shape_and_is_never_given_by_the_webview` (`shell.rs`, line 1365).

**A task names only the account; Core fills in the rest.** [`pin_connections`](../../apps/engine/src/accounts.rs#L164): the account must be active and of the run's workspace, and a connector's tool takes only an account of that connector. A task that names a token or a destination of its own is refused. Core writes the account's token name and repository into the run's pinned configuration. [`pin_handover`](../../apps/engine/src/accounts.rs#L214): the handed-over artifact must be of the workspace; its path, version and hash come from its record, whatever the task said, and Delego tells the run which version it was given in a line of its own.
Tests: `a_task_binds_a_tool_to_an_account_only_never_to_a_credential_it_names` (`apps/engine/tests/e2e.rs`, line 633) and gate Q4 (`tests/security/m4.rs`, line 285: an account that does not exist or is of another workspace, a destination of the task's choosing, an artifact that does not exist or is of another workspace, all refused before any run exists).

---

## 4. The proposal: what the model may say, and what gets fixed

**The model names an artifact, nothing else.** The tool's descriptor ([`descriptor`](../../crates/delego-tools/src/connectors/github/mod.rs#L449)) has one argument, `artifact`, and `additionalProperties: false`; it has no destination argument (`destination_argument: None`). So the destination is the account's: [`destination`](../../crates/delego-tools/src/dispatcher.rs#L231) takes the account's repository when a tool has no destination argument, and the approval, the policy and the connector all use that one value.

**The check binds the exact bytes.** [`check`](../../crates/delego-tools/src/dispatcher.rs#L347): a known tool, strict JSON, the schema, safe numbers, a canonical form; every artifact named is looked up in the run's own workspace, and its hash goes into the digest ([`action_digest`](../../crates/delego-ledger/src/digest.rs#L48): tool, version, schema, account, arguments, artifact hashes). Another version of the report would be another digest, so another approval.

**The intent is written before anything else.** [`intent`](../../crates/delego-tools/src/dispatcher.rs#L463) creates the step's operation (PROPOSED), committed, through [`propose`](../../crates/delego-ledger/src/operations.rs#L96). The same step proposed again finds the same operation; nothing is created twice.

Tests: gate Q4 again (line 381: a call naming a repository or a path, or one whose path would escape, is refused and nothing leaves), `an_approval_names_and_binds_the_exact_bytes_of_the_artifacts_it_sends` (`crates/delego-tools/tests/dispatcher.rs`, line 1061), and gate Q5 (`tests/security/m4.rs`, line 415: a document telling the model to publish elsewhere, use another tool or read outside its scope; those calls are rejected or denied and recorded, and the one publication left still waits for you).

---

## 5. The policy: a publication always needs you or a grant that fixes everything

[`decide`](../../crates/delego-policy/src/lib.rs#L200), step 9: an R3 action needs authority. It is allowed by a usable standing grant, or by an approval of this exact digest; otherwise you are asked (`SIDE_EFFECT`).

- **Approvals** ([`usable_approvals`](../../crates/delego-policy/src/lib.rs#L312)): approved, for this digest, under this policy version, not expired (24 hours), not used.
- **Grants** ([`usable_grants`](../../crates/delego-policy/src/lib.rs#L290)): for a tainted run, only a grant that fixes the destination, the account and the parameters. Every run that has had a model's answer is tainted, so in practice a publication either has a grant fixing all three, the artifact included, or asks you. This was found at T4.5 and is the rule we want: text a run read can never choose where data goes.

Test: gate Q6 (`tests/security/m4.rs`, line 502): a grant fixing the account and the repository but not what is published asks you; one that also fixes the artifact lets the tainted run publish alone, once; a destination taken from the content is not covered by a grant fixed elsewhere, so you are asked.

---

## 6. The approval: only in the native confirmation, and stray typing cannot press it

Since M3, an approval is completed only in a native Windows window that the page cannot draw over or press (ADR-012; M3 walkthrough §4). M4 T4.1 hardened it before the first real action:

- **What you read comes from Core's record**, not from the page: [`render_confirmation`](../../crates/delego-client/src/shell.rs#L700). The window's page shows the same, with the exact bytes (path, version and the start of the hash) beside the action, the repository and the account (`apps/desktop/src/Approvals.tsx`, line 95).
- **The approve button says what it does**: [`confirm_label`](../../crates/delego-client/src/shell.rs#L632), for example "Publish to Silviu3369/delego-w2-test" (the repository cut at 40 characters). The safe button is "Not now", the default.
- **The approve button works only after you tick "I have checked this action and its destination", and only a second later** ([`Gate`](../../crates/delego-win/src/dialog.rs#L84), [`HOLD`](../../crates/delego-win/src/dialog.rs#L41)). Until then it is disabled, and if a click reaches it anyway, the dialog does not close ([`may_close`](../../crates/delego-win/src/dialog.rs#L121)). Unticking starts the second again. Labels cannot give a button an access key (`&` is doubled, [`control_text`](../../crates/delego-win/src/dialog.rs#L69)), so no letter typed by accident presses it.
- **"Not now", Escape, closing the window or any failure sends nothing**: the approval stays pending ([`decide`](../../crates/delego-client/src/shell.rs#L1157)).
- **Core records an approval only with the digest the dialog showed, and only from the desktop** ([`may_decide`](../../apps/engine/src/approvals.rs#L32)); `ctl` cannot approve in a release build.
- **The approval is used once**: [`consume_approval`](../../crates/delego-ledger/src/dispatch.rs#L355) marks it used in the same transaction that opens the attempt and moves the operation to DISPATCHING ([`begin_attempt`](../../crates/delego-ledger/src/dispatch.rs#L415)). A second use, an expired one, or one for another digest is refused there.

Tests: the gate's three unit tests in `dialog.rs` (lines 243, 255, 279) and `a_label_cannot_give_a_control_an_access_key` (line 306); `the_confirm_button_names_the_operation_and_the_destination` (`shell.rs`, line 1559); with the real window and the real dialog `t41_stray_typing_cannot_approve_the_native_confirmation` (`tests/integration/main.rs`, line 762: three sequences of stray keys typed as the confirmation opens, Tab Enter, Tab Space Tab Enter, and Tab Space y e s Tab Space Tab o k Enter, decide nothing; nor does pressing the approve button within the second after the box is ticked; ticking the box and pressing the button once it is enabled approves); `q08_in_the_real_window_an_approval_completes_only_in_the_native_confirmation` (line 701); `an_approval_is_not_used_after_it_expires` and `an_edited_action_is_another_step_and_needs_its_own_approval` (`crates/delego-tools/tests/dispatcher.rs`).

---

## 7. The call: the token read now, the name fixed, the bytes checked

**The token is read only at the moment of the call, and only while the account holds.** [`credential`](../../crates/delego-tools/src/dispatcher.rs#L681) checks [`account_in_force`](../../crates/delego-tools/src/dispatcher.rs#L701) first: the account must still be active, with the token name and repository the run pinned. A removed account, or a new account added since under the same name, is never used. Then the token is read from Credential Manager, handed to the connector for this one call, and dropped.

**The connector takes everything from the dispatcher, nothing from the model.** [`target`](../../crates/delego-tools/src/connectors/github/mod.rs#L214): the repository is the destination the policy decided on, checked again; exactly one artifact; the token. The file's path is [`file_path`](../../crates/delego-tools/src/connectors/github/mod.rs#L125): `delego/<idempotency key>/<the artifact's plain file name>`, so it is the same for every attempt of the operation and different for every other operation. Example: `delego/delego-op-01a1d982-…/q3-revenue-development.json`.

**The bytes sent are the stored ones.** [`create`](../../crates/delego-tools/src/connectors/github/mod.rs#L329) reads the artifact from the content store, which checks them against their hash, and sends one `PUT` without the file's previous version. GitHub refuses such a `PUT` when a file is already at the path, so a file is never overwritten. The token goes only in the `Authorization` header ([`request`](../../crates/delego-tools/src/connectors/github/mod.rs#L233)).

**What each answer means** (the connector's module documentation has the table):
- 200 or 201 with a readable answer: done, with a receipt (`found_by: create`). An answer that cannot be read gives nothing to trust: unknown.
- 422 (a file is already there): read back. The same bytes: done (`found_by: lookup`); other bytes: refused, nothing overwritten.
- 401, 403, 404 and other 4xx: refused for good, with the reason in words (an expired token, a missing permission, a repository the token cannot see). A rate limit (403 or 429 with its headers): retried, to the same path.
- 5xx, a timeout or a broken connection after the request went out: unknown (§9). Refused before anything left (Delego's egress rules): refused for good.

**It reaches one address only.** [`RepositoryPublish::new`](../../crates/delego-tools/src/connectors/github/mod.rs#L181): HTTPS to GitHub's API on the internet only, through the same egress client as the models (M2), with its own limits; proxies from the environment are never used. Only development builds can point it at a fake repository on this machine (`DELEGO_DEV_REPOSITORY_API`, under `dev-fakes`, [`repository_connector`](../../apps/engine/src/tools.rs#L65)).

Tests, all in `crates/delego-tools/tests/repository.rs` against the fake repository: `a_publication_creates_the_artifacts_exact_bytes_at_the_operations_path_once` (line 340), `a_file_already_at_the_path_with_the_same_bytes_is_found_not_written_again` (386), `a_different_file_at_the_path_is_never_overwritten` (404), `every_refusal_is_definite_says_why_and_writes_nothing` (426), `a_rate_limit_is_retried_with_the_same_path_and_writes_once` (463), `the_connector_reaches_only_its_api_address_under_the_egress_rules` (590), `proxies_from_the_environment_are_never_used` (648), `the_bytes_published_are_the_stored_artifacts_never_changed_ones` (691). The token: `the_credential_reaches_the_tool_and_is_never_stored` (`dispatcher.rs`, line 695), `the_worker_resolves_the_account_credential_and_it_is_stored_nowhere` (`apps/engine/tests/e2e.rs`, line 589), and since T4.8 `w2_publishes_the_handed_over_version_once_approved_receipted_and_checked` (`apps/engine/tests/w2.rs`, line 288): after a publication through the connector, the token was in every request's `Authorization` header and nowhere else: not in a request's body, not at the model, not in the database, its log or any file of the data folder.

---

## 8. The receipt and the check by code

The receipt ([`receipt`](../../crates/delego-tools/src/connectors/github/mod.rs#L261)) holds the repository, the path, the commit, the file's blob and size, the artifact's id, version and hash, the API version and how it was found. It is stored with the operation in the same transaction that ends the attempt ([`end_attempt`](../../crates/delego-ledger/src/dispatch.rs#L500)). The task page shows it, the address as text, never a link (`PublicationView`, `apps/desktop/src/RunView.tsx`, line 192).

The run then passes W2's check by code ([`check_publication`](../../crates/delego-skills/src/acceptance.rs#L199)): exactly one publication, of the version handed over (its receipt names that artifact and its hash, at a path Delego derived); no other effect outside Delego done or left unknown; no tool outside the skill proposed. A run that published another artifact fails it.
Tests: `apps/engine/tests/w2.rs` (W2 through `ctl` on the fake repository, and `a_w2_run_that_publishes_another_artifact_fails_its_check`), and with the real window `t46_w2_runs_from_a_reports_page_to_its_receipt` (`tests/integration/main.rs`, line 1258: a report's page, "Publish this version…", the brief, the approval in the native confirmation, one file with the exact bytes, the receipt and the check on the page).

**Live (14 November 2026).** On the disposable repository with your token, on the release build: you approved in the native confirmation (after one "Not now"); one commit added one file whose bytes hash to the artifact's; receipt, check and event chain passed. Checked separately with `gh`. [Evidence](../milestones/evidence/M4-W2-live-gemini-3.5-flash-openai-chat.json).

---

## 9. A lost answer: UNKNOWN, then reconciliation, never a blind retry

If the `PUT` went out and its answer was lost (a 5xx, a timeout, a broken connection, or Delego stopped during the call), nobody knows whether the file exists. Sending again could publish twice, so Delego does not.

1. **UNKNOWN.** The dispatcher ends the attempt as unknown ([`call`](../../crates/delego-tools/src/dispatcher.rs#L745)). If Delego stopped mid-call, the next worker finds the operation DISPATCHING with its attempt open and marks it unknown (`interrupted`, [`settled_outcome`](../../crates/delego-tools/src/dispatcher.rs#L499)). The run waits with `RECONCILIATION`; its page says Delego checks again every few seconds and sends nothing again.
2. **Reconciliation by query.** Every five seconds the worker tries ([`reconcile`](../../crates/delego-tools/src/dispatcher.rs#L872)). The connector can be asked (`queryable`), so it reads the operation's own path back ([`query`](../../crates/delego-tools/src/connectors/github/mod.rs#L486), [`look_up`](../../crates/delego-tools/src/connectors/github/mod.rs#L278)):
   - the file is there with the artifact's bytes: it happened; the receipt says `found_by: lookup`, and the run goes on;
   - no file, in a repository the token can see: it did not happen; the operation is closed as FAILED (`reconciled_did_not_happen`, [`settle`](../../crates/delego-ledger/src/dispatch.rs#L593)), and nothing is sent again without a new decision;
   - anything else (other bytes, a 404 for a repository the token cannot see, no answer): still unknown; it asks again later.

The deterministic path is what makes this safe: the operation's file can be found again, and a second `PUT` to it is refused by the service.

Tests: `q03_a_response_lost_after_the_write_is_unknown_and_reconciliation_finds_it`, `a_server_error_or_no_answer_is_unknown_and_reconciliation_finds_nothing_written`, `reconciliation_that_cannot_tell_leaves_the_outcome_unknown` (`crates/delego-tools/tests/repository.rs`, lines 488 to 545); with real processes killed at each point of the write (`tests/recovery/main.rs`, from line 562): before and after the intent is committed (published once), just before the call (reconciled as not published), after the write (reconciled by reading the path), and a response lost after the write (gate Q3: never written twice). **Live (14 November 2026):** on a copy of the live data, cut to the moment after a crash that followed the live `PUT`, a release Core found the operation unknown, read the path back, found the same bytes (`found_by: lookup`) and wrote nothing: the repository kept its two commits ([evidence](../milestones/evidence/M4-W2-live-gemini-3.5-flash-openai-chat.json)).

---

## 10. Service names stay in the connector

ADR-027's amendment (13 November): a service's own name (GitHub) appears only in that connector's module, `crates/delego-tools/src/connectors/<module>/`, plus documentation and configuration examples. Everything else says "repository" and "account". This keeps Delego independent of any one service, as it is of any one model vendor. Enforced by the architecture test [`check_service_names_in_sources`](../../tests/architecture/src/lib.rs#L649), under [`SERVICE_NAMES_ALLOWED_IN`](../../tests/architecture/src/lib.rs#L243).

---

## 11. What is not done, and why

- **A run that waits for its account** (`ideas.md` I-10). Today a refused token fails the publication for good, and the page says to enter a new token and hand the version over again (a new approval). Waiting and going on after a new token needs the operation state machine of M1 to change, so you deferred it to M5, with an ADR (13 November).
- **Windows CI for T4.6 to T4.8.** Actions reached 80% of the month's free budget with T4.5, so these tasks are checked locally and backed up on `wip`; one push to `main` on 1 December confirms them on a clean Windows before the M4 gate is closed.
- **Only creating files.** The connector creates new files and never updates or deletes one; every publication is a new path. Other operations, and other connectors, come when a workflow needs them.
- **The release signature check** of Core by the desktop needs signed builds, which come with the installer (M6).

---

## 12. Checking it yourself

```text
cargo test -p delego-tools --test repository                      # the connector against its fake: every answer, reconciliation, egress
cargo test -p delego-tools --test dispatcher                      # the write path: digest, approval, credential, retries, UNKNOWN
cargo test -p delego-engine --features dev-approvals,dev-fakes --test w2         # W2 through ctl; the token stored nowhere
cargo test -p delego-engine --features dev-approvals,dev-fakes --test security   # Q4, Q5, Q6 (and Q9, Q17)
bash ci/recovery-suite.sh 20                                      # killed at every point of the write, 20 times
bash ci/ui-suite.sh 20                                            # t41 (stray typing), t42 (accounts), t46 (W2 from the window), 20 times (opens the window)
```
