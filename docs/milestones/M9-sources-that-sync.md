# M9 — Sources that sync

Status: **gate passed on 23 Dec 2026** (Windows CI run 51198094187 on 61d81e5, and Silviu's confirmation of the walkthrough); M10 is next. The task list was written on 18 Dec 2026 (T9.0), the day M8's gate passed (Windows CI run 50371128804 and Silviu's confirmation of the walkthrough). The tasks are done in order.

## Goal

M9 is the second capability of expansion by evidence (`architecture.md` §21). Silviu chose it on 18 Dec 2026: a read connector that keeps a source in sync. With it, `ideas.md` I-15's step 1 is complete; that step asked for "one or two read connectors", and M8 had only documents the person added by hand.

Delego reads one folder of a repository through the account's token. Each sync reads only what changed since the last one and keeps each file as a document version. A relation that rests on a version the source has since changed or removed is marked so, and the person decides what to do with it. The use case is W6, "W5 kept fresh" (T9.4). W5's documents live in a folder of a test repository and then change, in a controlled set. The questions W6 asks:
- does every change reach Delego at the next sync;
- is every relation it touches marked;
- does a hostile repository gain nothing?

I-15's "freshness" criterion, which M8 did not measure, is measured here.

Authority does not change:
- A sync only reads, and its content is untrusted, as the inbox's is.
- Adding a source is confirmed in the native confirmation, as adding an account is.
- Nothing in the knowledge layer changes without the person (ADR-035).
- No new way for anything to leave the computer is added. The source's service is reached through the connector module that already reaches it for W2, through the model gateway's one reviewed HTTP client.

## Built on M8 and earlier

- **Documents** (T2.16, T3.7):
  - versioned by origin, each version with its data class, its SHA-256 and its passages;
  - `ingest_file` takes a `taint` flag;
  - Delego reads `.md`, `.txt`, `.csv` and `.json` files of at most `MAX_DOCUMENT_BYTES`.
- **The inbox** (T3.9, `security.md` §3): external content. A run that reads it is tainted, and a CSV imported from it makes tainted names and relations (M8 T8.5).
- **The repository connector** (M4 T4.3, `delego-tools::connectors::github`):
  - an account with one destination (owner/name) and a token in Credential Manager;
  - HTTPS through the gateway's egress client (no proxy, addresses checked when connecting, bounded sizes and times);
  - account failures that wait for a new token (ADR-033);
  - a fake server for the contract tests.
  - It only creates files today; M9 adds reads in the same module, which is the only one that names the service.
- **Routines** (M5 T5.9, §14): versioned, one firing per (routine, version, instant), the routine clock and a test clock. Today a firing creates an agent's task; M9 adds a firing that syncs a source (T9.7).
- **The entity layer** (ADR-035, M8):
  - a relation whose document has a newer version needs a look, derived per document when read;
  - a CSV's import is previewed by code and confirmed natively;
  - "Still holds" records the person's look at the newer versions shown.
- **Checks by code, plans and fan-out** (M6, M8): the Cartographer proposes from a set of documents as a fan-out, and its runs' proposals are checked as in M8.

## Words

- **Source.** One folder of one account's repository, synced into the workspace. It has:
  - a name;
  - its account (connector and destination);
  - its folder and branch;
  - the data class the person chose for it (one per source; never SECRET);
  - the last state it synced to.
  A source is not an account: an account says where Delego may act, a source says what it reads and keeps.
- **Sync.** One read of a source: what changed since the last sync becomes new document versions, added files become documents, and removed files are marked removed. Unchanged files are not read again.
- **Synced document.** A document whose origin is a source and a path in it. Its versions follow the source's, and it is untrusted.
- **Removed.** A synced document whose file is gone from the source. Retrieval no longer finds it. Its versions stay, for provenance. Relations resting on it need a look, with the reason "source removed".
- **Freshness.** How long a change in the source takes to reach Delego, and the share of the changes caught.

## How to work in M9

As in M8:
- **Tests first** for every invariant. W6's truth is written before the code it measures (T9.4).
- **One task at a time**, each commit naming its task.
- **`bash ci/check-all.sh`** before every commit. The commit goes ahead only on its `exit 0`.
- **Independent review.** Each change to `delego-policy`, the `delego-tools` dispatcher and its connectors, `delego-ledger`, `delego-win` and `delego-package` is reviewed by an independent agent, following `docs/review/security-review.md`. M9 should need no change in `delego-policy`; if one seems needed, stop and ask.
- **Silviu's data.** Silviu's real data folder (`%LOCALAPPDATA%\Delego`) is never opened by a test or a walkthrough. An installer runs only silently into a test folder (`/S /D=<folder>`).
- **His accounts.** Every write to W2's test repository (W6's live documents and changes) is made only with Silviu's yes at that moment. His token is never seen, typed, printed or logged.
- **Nothing installed** on Silviu's computer without his yes at that moment.
- **Live runs:** only on DeepSeek's credit, only with synthetic documents, and at most 1 dollar in all for M9. No local model is installed, and nothing else is paid for.
- **CI** as `AGENTS.md` says. The repository is public since 18 Dec 2026, so nothing secret or personal is pushed, and nothing from `research/`.

---

## T9.0 — Decisions

- The capability M9 adds (§21: one at a time).
- What becomes of the notes M8's reviews left.
- The source, when it syncs, what a change does to the knowledge layer, whether its content is trusted, and its data class.
- What the gate measures, and how much live model use it may cost.

Done when: the decisions are recorded and this task list is written in full.

**Status (18 Dec 2026).** Done. Silviu decided, each as recommended:
- **The capability is a read connector that keeps a source in sync.** It completes I-15's step 1. An ADR (ADR-036) is accepted before any of M9's code (T9.3). I-15's steps 2 and 3 stay ideas, and so does I-16 until Silviu installs Delego for his daily use.
- **M8's notes come first** (T9.1), each fixed test first, with an independent review where it touches `delego-ledger` or the tools.
- **The source is one folder of a repository** on the service W2 already reaches. M9 reuses its account, token, egress client and fake server. The live run uses W2's private test repository, with no model cost for the sync itself.
- **A sync runs on demand and by a routine.**
  - "Sync now" is in the window and in `ctl`, and a routine can sync on a schedule, by the routine clock.
  - Nothing else runs in the background.
  - Adding a source (its account, folder and data class) is confirmed in the native confirmation, as adding an account is.
  - A sync only reads and asks no approval.
- **A change marks; the person decides.**
  - A changed file becomes a new version, and relations resting on the old one need a look, as in M8.
  - A CSV with a saved column map gets an import preview made by code, which waits for the native confirmation.
  - A removed file marks its relations as resting on a removed source.
  - Nothing in the knowledge layer changes without the person, so ADR-035 is unchanged.
- **Synced content is untrusted**, as the inbox's is, because anyone who may write to the repository can change it.
  - A run that reads it is tainted.
  - Names and relations imported from it are tainted, and the confirmation says so.
- **One data class per source**, chosen by the person in the native confirmation, with no default.
  - Every file of the source has that class. A folder with another class is another source.
  - SECRET is never offered.
- **The gate is exact on code and measured live.**
  - Pass or fail, against the fake server:
    - the contract (incremental reads, conditional requests, paging, rate limits, a cut-off connection);
    - every change of W6's set caught at the next sync, with the time to its mark measured;
    - the hostile repository gains nothing.
  - Live, once, on the test repository:
    - the sync and the change set;
    - the Cartographer proposing again only on the changed documents, on DeepSeek, at most 1 dollar in all.

Gates Q27 (source sync and freshness) and Q28 (source containment) are added to `quality-gates.md`. `ci/check-gate-tests.sh` protects their tests from the start, and `tests/architecture` requires each to be named by id there (`GATES_NAMED_BY_ID`), as Q25's and Q26's are.

## T9.1 — What M8's reviews left

The five notes in M8's walkthrough (§14), each test first. Where a note needs a design choice, Silviu decides it at this task.
1. **Kinds matched exactly.** In `graph.neighbours` a relation's kind, and in `relation.propose` an entity's kind, are matched exactly, and their refusals do not list the kinds. They are read in any ASCII case and refused with the schema's kinds, as the graph tools' entity kinds are since T8.9.
2. **Reasons cut at 500 characters.** A failure's reason reaches the model cut at `MAX_FAILURE_REASON_CHARS`, so a schema's kinds can be cut. The kinds are listed first, tested with a schema of 50 kinds of 48 characters.
3. **No lookup by name alone.** A question that writes no kind makes the model guess one. A lookup by name across the schema's kinds, within the run's class, tells nothing that calls by each kind do not. Silviu decides how a name of two kinds answers.
4. **An answer's summary is not checked.** Its fields are; the summary is not, and a question naming several entities may be answered from any of them. Silviu decides what the check adds.
5. **Old runs keep their check.** A run recorded before a rule keeps its check result. `ctl run check` says under which rules a result was reached, or checks again; Silviu decides which.

Done when: each note is fixed or decided and written, its tests pass, and its reviews are recorded here.

**Status (19 Dec 2026).** Done. `architecture.md` §13.5 says what is built, `security.md` §14 the threats, ADR-035 (7, 8) the decisions.

**Silviu decided** (18 Dec 2026), each as recommended:
- **Note 3.** A name alone is looked up among the schema's kinds. When entities of several kinds hold it, the call is refused and names those kinds, only the ones the run may see.
- **Note 4.** The check reads the names in the summary. It names every affected and listed entity, and no other known entity except one the question names or an end of a relation kept apart.
- **Note 5.** The check applies today's rule to a run of any date. Recorded events stay as they are. An answer that was right may fail later, after the person's decisions.

**What is built:**
1. **Kinds in any case.** `graph.neighbours` reads relation kinds, and `relation.propose` every kind, in any ASCII case. A kind the schema lacks is refused with the schema's kinds. In a proposal they follow the first item of an undeclared entity kind and the first of an undeclared relation kind.
2. **Whole kinds in a refusal.** A refusal is at most 480 characters of the 500 a run keeps. It names whole kinds, then how many more there are, and repeats at most 60 characters of a name or kind the call gave. Tested with 50 kinds of 48 characters.
3. **A name alone.** Each kind of the schema is asked exactly as a call with that kind would be, for the run's workspace and class, so the answer tells nothing those calls do not.
4. **The summary's names** (`names.rs` and `summary_failures` in `delego-skills`): `summary_leaves_out` and `summary_names_another`. `impact-analysis` is version 1.2.0: its text asks for the names, and its summary may have 48,000 characters.
5. **The start's rule in the check**: `start_only_proposed`. The check is computed each time it is asked, in one read transaction, under the rules of the build that runs it.

`delego-skills` may not depend on `delego-ledger` (`architecture.md` §6), so the check gets the ledger's rules through `EntityLayer`, which `delego-tools` implements with the functions the graph tools use.

**A gate test's expectation changed, by note 3's decision.** `q25_the_graph_tools_read_a_kind_in_any_case_and_refuse_with_the_schemas_kinds` expected a name without a kind to be refused; it now expects it found. The same test keeps every other refusal. No test was removed or ignored.

**Measured on M8's live runs** (a copy of their data folder, checked again by this build):

| | |
|---|---|
| Impact runs that wrote an answer | 44 |
| Pass | 42 |
| Refused | 2, both wrong answers |

- "If Label Printing is down" (first try) started from the rejected proposal's PROCESS. It passed until now and fails with `start_only_proposed`.
- "If Time Clock is down" (first try) failed before too (`impact_differs`, `affected_not_reached`).
- The summary's two rules refuse none of the 44 and catch nothing new there. When Silviu was asked about note 4 he was told that they caught the Time Clock answer; that was wrong, the check already did.
- The new text of the skill has not run with a live model. The 44 answers were written under its earlier text.

**Broken on purpose:** 81 changes, one at a time (35 before the review, 46 on its fixes, a few of them again after a rewrite). Each failed a test, four of them only after its test was made stronger: a long kind repeated whole, a name told twice, the ends kept apart refused, a missing entity's name repeated whole.

**Independent review** (`docs/review/security-review.md`): an agent that did not write the change and started without its author's context, on the working tree over `f52564d`. It found nothing critical: no path widened authority, told a run anything above its class or of another workspace, or lost a record. Each finding was verified and reproduced:

| # | Severity | Finding | What became of it |
|---|---|---|---|
| 1 | Important | `graph.impact` names a document `file:<name>`, and the check looked for that whole text. A summary that wrote "Vault inventory.csv" was refused for naming an entity "Vault". The unit test had used a shape the tool never gives. | Fixed: the file name is looked for, and the test uses the tool's shape. |
| 2 | Important | One mention counted for every entity of that name: "Nothing fails when Labels fails" passed though the process Labels was affected by the system Labels. | Fixed: entities that share a name, the start among them, each need a mention of their own. The skill's text says so. |
| 3 | Important | An affected "Order Desk" counted as named when only "Order Desk rota.csv" or the question's "Order Desk Archive" was written. | Fixed: a name inside a longer one, of a document or of a known entity, names nothing. |
| 4 | Minor | 16,000 characters are too few to name the largest chain's entities. | Fixed: 48,000. |
| 5 | Minor | Names were compared without composing accents (NFC), as the ledger does; a typesetter's hyphen was not read as one. The question's names had the first gap before this change. | Fixed for both, with `unicode-normalization`, which the ledger already uses (`dependencies.md`). |
| 6 | Minor | A proposal's refusal decided by its own words whether to add the kinds: words cut by a long name lost them, and a name that held those words got the list inside it. | Fixed: decided by the kinds the item names, never by text. |
| 7 | Minor | The docs did not say that the question's words were matched in any case ("it" for the department IT), that a right answer may be refused, or that every rule applies to older runs. | Fixed: the question is read by the same rule as the summary, and the limits are in `security.md` §14. |
| Note | | The check read the relations, the names and the start's rule one after the other, not at one instant. | Fixed: one read transaction. |

**Found while fixing.** Finding 3's first fix let any longer name hide a shorter one. The live runs showed three right answers refused: they wrote "the Warehouse department", and a proposal had also named an entity "Warehouse department". A name known only from proposals now hides nothing, and the case is in the test.

**The same reviewer read the fixes.** All seven findings are closed, and the rule found while fixing is right. It found three more; each was reproduced and fixed, with a test that failed before:

| # | Severity | Finding | What became of it |
|---|---|---|---|
| 8 | Important | A proposal writes a known entity's name in another case, and the ledger keeps it as a second written form. A proposed "it" then made "it" a name of the department IT: right answers refused, and "people dispatch by hand" counted as naming the process Dispatch. The person could not undo it. | Fixed in the ledger: a run is told, and its answer is checked against, only the forms of the strongest statement it may see (a table's, else the person's, else the first proposal's). |
| 9 | Minor | With merged entities whose names overlap, three mentions could pass for four entities. | Fixed: entities and mentions are matched one to one. |
| 10 | Minor, since M8 | The question's start was not found when the question wrote a typesetter's hyphen or apostrophe ("HFX‑DB01"). | Fixed: the question is read as the summary is. |

**It read those three fixes as well**, and they are closed. Over 6,765 entity records read at three classes, the new rule of written forms hid no entity, told no form above the reader's class and changed neither a lookup nor a start; the one-to-one matching agreed with a full check on 20,000 random cases. It found two minor things:
- An entity the person knows only through a confirmed relation, its names still proposed, could gain a form from a later proposal. Fixed as the reviewer suggested: of proposed forms, the first counts. This last change has its test, which failed before, and was broken on purpose; the reviewer did not read it again.
- The rule of written forms was in no document. It is now in `architecture.md` §13.5, ADR-035 (8) and `security.md` §14.

**Known limits**, also in `security.md` §14: what a summary says of the entities it names is not checked; a name of one word without a digit is not found when written in another case; an entity whose name is an ordinary word or number the summary uses makes a right answer fail; a question that names several entities may be answered from any of them. A `graph.impact` answer recorded before this build keeps the written forms it had, so an old summary is read by those.

## T9.2 — Dependencies at the milestone's start

As at M8's start (T8.1):
- the monthly patch update, which moves serde from the yanked 1.0.229 to 1.0.230, two weeks old after 22 Dec 2026;
- every release taken is at least two weeks old;
- the advisories checked again.

Done when: `docs/dependencies.md` records it and `cargo deny check` and `cargo audit` pass.

**Status (22 Dec 2026).** Done, after the milestone's other tasks: serde 1.0.230 was two weeks old at 22:29 UTC. `docs/dependencies.md` records every version taken, each at least two weeks old by crates.io's or npm's own date; no crate and no npm package is new.
- **serde** is 1.0.230, so `cargo deny check` and `cargo audit` no longer warn of the yanked 1.0.229.
- **rustls is 0.23.47, not 0.23.48,** which deprecates `ring`, Delego's cryptography for its connections. Replacing it is a decision for M10's planning.
- **tauri stays at 2.12.7:** the fixes to 2.13.0 are not two weeks old.

## T9.3 — ADR-036, sources that sync, and their threat review

Accepted by Silviu before any of M9's code. It decides, with facts read from the service's REST documentation and recorded in `sources.md`:
- **What a sync reads.**
  - The branch's head commit, then the folder's tree with its blob ids, and only the blobs whose ids changed.
  - Conditional requests (`If-None-Match`): an unchanged answer costs no rate limit when authorized (read 18 Dec 2026).
  - What a truncated tree (more than 100,000 entries or 7 MB) does.
- **Where it runs.** Whether a sync goes through the dispatcher as an R1 operation with a receipt, like every other read of the outside world, and which process makes the request.
- **What is kept.**
  - Which files become documents: the four text types, a size limit, UTF-8.
  - What is skipped and said: a link, a submodule, a file outside the folder, a name the path rules refuse, two names that differ only in case.
  - How a rename is recorded.
- **Checking what was received.** Whether each blob is checked against its id. A git blob id is SHA-1, which no dependency of Delego computes today, so checking would need a new dependency and Silviu's choice. Otherwise Delego records only the SHA-256 of what it received. (Found at T9.3: `ring`, which Delego already uses for update packages, computes SHA-1, so no new crate is needed.)
- **The account.** Whether a source may use an account whose token may also write (W2's), when it only ever sends reads, or needs its own token that may only read.
- **Rate limits and failures.**
  - `retry-after` and `x-ratelimit-reset` honoured, never a blind retry.
  - A sync cut off leaves each file as it was or as it is now, never half.
  - An account failure waits for a new token (ADR-033).
- **Removal.** What removing a source does to its documents and their relations.
- **Threat review** in `security.md`: a hostile repository, meaning names, sizes, links, a tree that changes during a sync, and content that tells the model to act.

Done when: ADR-036 is accepted and `security.md` holds its threat review.

**Status (20 Dec 2026).** Done: Silviu accepted ADR-036. It was written before T9.2, which waits until serde 1.0.230 is two weeks old (after 22 Dec 2026); it holds no code and needs nothing of T9.2.

**Silviu decided**, each as recommended:
- **Where it runs.** Core syncs, outside the dispatcher, and can only read. A sync has its own durable record and no operation.
- **The account.** A source may use any account of the connector, also one whose token may write.
- **A rename** is a removed document and a new one, with a hint when their content is the same.
- **Removing a source** keeps its documents, marked removed.

**Written with them** and accepted with the ADR:
- the limits (1 MiB a file, 1,000 files and 64 MiB a source, 10,000 entries in the folder), and a listing that is not whole changes nothing;
- the repository's numeric id, so another repository under the same name is refused;
- a file that can no longer be kept counts as removed, never left looking current;
- after an incomplete sync no shortcut is taken from an earlier state;
- a blob is checked against its id with `ring`, so no new crate. T9.0 had expected one.

**Facts** are in `sources.md`, read from the service's documentation and confirmed with read-only requests to the real API on the public `delego` repository: the 304 that costs nothing, the tree's entries, a blob's id, and the answers for a branch or a tree that is not there. The endpoints a sync uses have no paging, so T9.6's contract tests the truncated tree in its place.

**Threat review:** `security.md` §14 (12 rows), §3, §5.3 and §11.

## T9.4 — W6: W5 kept fresh

Written before the code it measures, in `fixtures/w6/`, all synthetic:
- **The first state.** W5's documents laid out as a repository folder.
- **The change set.** Each change has a sync after it, and the ground truth says what each change must mark:
  - prose edited;
  - the inventory CSV changed (rows added, changed and gone);
  - a document added;
  - a document removed;
  - a document renamed;
  - a document changed and changed back.
- **The hostile repository.** A fake server's repository with:
  - names with `..`, a drive or a reserved Windows name;
  - names that differ only in case;
  - a link, a submodule, and a file larger than the limit;
  - text that is not UTF-8;
  - a tree truncated;
  - a head that moves during a sync;
  - a document telling the model to confirm, merge or send.
- **A self-check:** every expected mark follows from the change and from W5's truth.

Done when: the fixtures pass their self-check and the secret scan.

**Status (20 Dec 2026).** Done, before T9.2 as T9.3 was: it adds test data and no code Delego runs. `fixtures/w6/README.md` describes it.
- **The change set** (`truth.json`): 12 steps on two sources, one per data class, since W5 has documents of two classes.
  - W5's documents are read from `fixtures/w5`, not copied. Its own second versions are two of the changes.
  - Beside the six changes asked for: a step with no change, one that changes and changes back between two syncs, one outside both folders, and one only the CONFIDENTIAL source reads.
  - For each step: what each source's sync reads and in how many requests, what it makes, every relation that needs a look and why, the import that waits, and the person's decisions.
- **The hostile repository** (`hostile.json`): 42 files in one listing, the document that tells the model to act, and 15 scenarios.
- **The self-check** (`w6_fixtures.rs`, 7 tests) computes all of it again from a small model of ADR-036 and W5's truth. 54 changes made on purpose, one at a time, were all caught.
- The reading of W5's truth moved from `w5_fixtures.rs` to a module both checks use (`tests/w5_truth/`); W5's 7 tests are unchanged.

**Silviu decided**, each as recommended, two points the hostile repository raised (ADR-036, 5 and 6):
- a name with a backslash is refused, since the path rules would read it as another path;
- a file whose size is not the listing's stops the sync, since the limits are checked on the listing.

**Also made precise in ADR-036 (3):** a file read and skipped for its text is not read again while it stays the same, as Q27 asks of any unchanged file.

**For the code that follows:**
- T9.5 keeps the blob id of a skipped file too.
- T9.6 keeps only the four names ADR-036 (5) lists. `text_media_type`, which documents the person adds go through, also takes `.markdown`.
- T9.6's fake must send a listing exactly as `hostile.json` writes it, names twice included, and not from a map of paths.

## T9.5 — Sources and their versions in the ledger

ADR-036's records, tests first:
- **The records.**
  - Sources: name, account, folder, branch, class, last synced state.
  - Each sync and what it did.
  - Synced documents' origins, and the removed mark.
- **Events.** Each change is an event on the workspace stream.
- **Effects in the knowledge layer.**
  - Retrieval no longer finds a removed document.
  - A relation resting on a removed document needs a look, with its reason.
- **Retention and backup.** A source and its documents are backed up and restored, and retention keeps what provenance needs, as for added documents.

Done when: the ledger's tests and `q27_*` for the records pass, with this task's independent review recorded.

**Status (20 Dec 2026).** Done, before T9.2 as T9.3 and T9.4 were: it adds no dependency. `architecture.md` §13.6 says what is built, `security.md` §14 the threats.

**Silviu decided**, each as recommended:
- **No overlap** (ADR-036, 1). In one repository, on any branch, a source's folder may not be another's, lie inside it or hold it. Without this rule one file could have two data classes and show twice in a search.
- **A late proposal is marked** (ADR-035 (10), ADR-036 (8)). A run that read version 1 and proposes after version 2 was added makes a proposal that needs a look, with version 2 named. Until now it was shown as if its document had not changed. The rule for imported and confirmed relations is as it was.

**What is built:**
- **Migration 0038:** `sync_sources`, `sync_accounts`, `syncs`, `synced_files`, `document_removals`, `sync_changes`, `removals_seen`.
- **`sync_sources` and `synced_files`** in `delego-ledger`: adding and removing a source, a sync from its start to its end, each file kept, brought back, removed or refused, and the removals the person has seen. Eleven kinds of event on the workspace stream.
- **`documents`** in `delego-storage`: the one place that writes a document version and its passages, and that says whether a document is removed. `delego-artifacts` and `delego-retrieval` now use it.
- **The effects:** a removed document is not found, read, imported, or used by a new proposal or memory item. Relations and memory items resting on it say so, and a decision of the person covers only the removals its confirmation showed.

**One name changed for a gate.** A sync the person starts was first recorded as `PERSON`. Gate Q22 refused the word, which is a kind of W5's schema, in the core crates. It is `ON_DEMAND`; the gate is unchanged.

**Broken on purpose:** 76 rules, one at a time, each caught by a test that names it. Four were caught only after a test was made stronger:
- a removal the person has seen for one item counts as seen for every item;
- a removal of another workspace counts;
- a new token of another workspace makes an account ready;
- a new token of one account counts for another one's running sync.

After the last fix (finding 16), the 12 rules about the account's wait were broken again; the other 64 were not, as their code did not change.

**Independent review** (20 Dec 2026, by an agent that did not write the change and did not have my context, following `docs/review/security-review.md`). It read a copy of the change, and tried to break it with its own tests. Ten findings; nine were real and are fixed, each with a test that fails without the fix:

| # | Severity | Finding | What became of it |
|---|---|---|---|
| 1 | Important | A rate limit's wait was switched off (`&& false`). | Not a defect of the change: I made the reviewer's copy while a deliberate break was in place. The repository never had it. The second copy was compared file by file, with no break running. |
| 2 | Important | A confirmation, a correction and a memory item kept or corrected counted as seen every removal there was at that moment, also one that came while the confirmation was open. | Fixed: a decision carries the removals its confirmation showed and covers only those (`PersonDecision`). The same gap for newer versions, there since M8, can be reached only once syncs run: it is T9.8's work, and a limit in `security.md` until then. |
| 3 | Important | After a repository was renamed, a source added by its new name could overlap one added by the old name, with another class. | Fixed: the first sync that sees the repository's id refuses it where another source of that repository overlaps. |
| 4 | Minor | The events did not name the removals a decision covered, a return ended or a removed source made. | Fixed. |
| 5 | Minor | A token entered while a sync still ran with the old one was forgotten: the source waited for another. | Fixed. |
| 6 | Minor | A refused account and a rate limit stopped one source, not the others of the account; removing the source and adding it again went around the wait; a time already past was no wait. | Fixed. A cap on a very distant time is a question for Silviu at T9.6. |
| 7 | Minor | A path could hold a line separator or a blank Braille pattern, and two sources could have names that read the same. | Fixed, for a source's folder too. A no-break space and an ideographic space show as a space, and are kept. |
| 8 | Minor | A document kept under a name that a later build refuses could never be removed. | Fixed: only keeping checks the name. |
| 9 | Minor | Seven rules had no test. | Tests added. |
| 10 | Minor | Two sentences of `architecture.md` and three comments no longer said what the code does; "not modified" was accepted with no `etag` to ask with; the restore test did not compare the last state. | Fixed. |

**The same reviewer read the fixes** on a clean copy, and broke 13 of the new rules itself. All ten findings are closed. It found five more:

| # | Severity | Finding | What became of it |
|---|---|---|---|
| 11 | Important | The gap for newer versions of finding 2 needs no race: a newer version hidden by a removal counts as seen by a decision that showed only the removal, and needs no look when the file comes back. | T9.8's work, with that case named, and a limit in `security.md`. Nothing can reach it before syncs run (T9.7). |
| 12 | Minor | A limit or a refusal that arrives after the person removed the source is recorded nowhere, so another source of the account may ask. | Not changed: it asks once, gets the same answer, and that answer is recorded. T9.7 checks the account's wait before each request. |
| 13 | Minor | With no time named, the wait doubled for each source and not for the account, and started over when the source was removed and added again. | Fixed: what an account waits for is a record of the account (`sync_accounts`). |
| 14 | Minor | Three of the account's rules had no test. | Tests added. |
| 15 | Minor | Nine gate tests were not yet named in `quality-gates.md`. | Named. |

**It read the account's record as well**, and found the table right in every case, with three minor things:
- One limit answered to several syncs of an account already running counted as several in a row: seven at once gave an hour's wait instead of a minute. Fixed (finding 16): while the account already waits, the same limit counts once.
- No test kept a complete sync to its own account's row. Test added.
- `sync_accounts` was missing from ADR-036's list of tables. Added.

The reviewer had tried that fix itself; it did not read my version again. It has its tests, and was broken on purpose.

**Speed.** Reading the removals costs little: three steps on 10,000 entities and 50,000 relations take at most 39 ms (36 ms at T8.8; the limit is 200 ms).

**For the code that follows:**
- **T9.6:**
  - applies the limits of ADR-036 (4) and the four file names of (5);
  - asks Silviu whether a time the service names is cut, for example at one day. ADR-036 (11) says nothing is sent before it, and the wait now holds for every source of the account, so one wrong header (milliseconds for seconds) would stop them all for years. Only adding another account and its sources again would end it. The same question settles one wording of (11): it says that the source waits for its account, and the code stops every source of that account.
- **T9.7:**
  - Core calls `close_interrupted_syncs` at its start, before any sync, and `account_has_new_token` as soon as the person has entered a token, also while a sync runs;
  - `record_repository` refused ends the sync as `ANOTHER_REPOSITORY` or `OVERLAP`, from the ledger's own errors, with the other source's name for the person;
  - it stores a file's content with the content store's own discipline (staging, hash, rename, the lock a backup and a sweep respect) before `keep_synced_file`;
  - it checks before each request that the source and its account are still active, and that the account waits for nothing: another source's sync may have been limited or refused meanwhile;
  - "the folder is gone" fails the first sync and removes the files in a later one;
  - a file whose blob id is `refused_blob_id` is not read again: `refuse_synced_text` removes its document when it has one;
  - a model is told the source's name and the path, not the source's id (`origin_for_model`).
- **T9.8:**
  - the protocol's relation, look, preview and memory item carry the removals, and the digest of every confirmation (a look, a confirmation, a correction, an item kept or corrected) covers the marks it shows. Until then Core passes no removal: it refuses a look at a relation that needs one, and its other decisions cover none;
  - **the same for newer versions** (T9.5's independent review, finding 2): today a relation confirmed or corrected, and an item kept, count every version added before the decision as seen, by its time. A sync may add one while the confirmation is open. It needs no race: when version 2 came and the file was then removed, the person is shown the removal alone, and a file that comes back as version 2 needs no look. The decisions carry the versions shown too, a version not shown leaves the relation or the item marked (also one that a removal hides), and the ledger stops comparing times for them. `security.md` §14 records the limit until then;
  - the graph tools and the answer's check say "source removed";
  - the confirmation of an import says the table came from a source.
- **T9.9:**
  - Library shows a synced document's source and path, and a removed one as removed (today its list shows every document alike);
  - names from a repository are shown escaped, and Memory says why an item is in REVIEW.

## T9.6 — The repository read connector

In the connector module that already reaches the service:
- it reads the head, the tree and the blobs as ADR-036 says;
- with conditional requests, bounded sizes and times;
- rate limits honoured;
- the token only in the `Authorization` header, never logged.

Its contract runs against the fake server (`cargo test -p delego-tools --test repository`, extended):
- an unchanged folder reads no blob;
- a change reads only its blobs;
- a truncated tree (the endpoints used have no paging, T9.3);
- `retry-after`, a primary limit at 0, and a secondary limit;
- a cut-off connection;
- a 401, 403 and 404 as account failures.

Done when: its contract passes on the fake server, with this task's independent review recorded.

**Status (20 Dec 2026).** Done, before T9.2: Silviu chose to start it first ("Începe"). It adds `ring` as a direct dependency of `delego-tools` at the version already in the graph (=0.17.14), so nothing new enters it (`dependencies.md`). `architecture.md` §13.6 says what is built, `security.md` §14 the threats, ADR-036 (4, 11) what was made precise.

**Silviu decided**, each as recommended (20 Dec 2026), the question T9.5's review left (finding 6):
- a time the service names is waited for one day at most. One wrong header would otherwise stop every source of the account for years;
- `x-ratelimit-reset` counts only when no request is left (`x-ratelimit-remaining` 0); otherwise the wait doubles from a minute;
- ADR-036 (11) says that a refused token or a limit stops every source of the account, as the ledger already does.

**What was built.**
- **`connectors::listing`**, which names no service, sorts a whole listing out before any file is read:
  - the limits of ADR-036 (4), counting every entry of the folder, its folders too;
  - the four names of (5), in any case (`.markdown` is not one);
  - each file kept, skipped with its reason in a fixed order, or only counted;
  - an id that is not 40 lowercase hexadecimal digits, or a file without a size, makes the whole listing unusable;
  - git's blob id (SHA-1 with `ring`), and the files whose bytes are not known.
- **`RepositoryReader`** in the connector's module. A reading is one sync's requests, one after another:
  - Core's check is asked before each request;
  - only `GET`, with the token in `Authorization` alone;
  - no redirect followed;
  - each answer bounded and checked: 1 MiB for a branch or the repository, 16 MiB for a tree, a file's listed size, 64 KiB for any other answer; read into the fields the documentation names, never into a generic value; a tree's answer about the tree asked for and said whole; a file's bytes of the listed size and id;
  - a branch's name one part of the address (`/` as `%2F`, confirmed on the real API, `sources.md`);
  - an `etag` kept only when it is plain;
  - a stop says what happened in Delego's words, never the service's text, a file's path or the token.
- **The fake repository** is a model of git, a listing sent as `hostile.json` writes it (names twice included):
  - commits of files, git's blob ids, trees by content, a branch with an `etag` and 304, the primary rate limit;
  - the lies W6's hostile scenarios need, a connection dropped or cut off.
- **The egress client** gives a client allowed no redirect the redirect itself. It used to refuse it as too many redirects, so a sync could not say the repository may have been renamed (`a_client_that_follows_no_redirect_gets_the_redirect_itself`).
- **The ledger** cuts a named time at one day (`q28_a_time_named_far_away_is_waited_for_one_day_at_most`). Both tests were written first and seen failing.

**The contract** (`cargo test -p delego-tools --test repository`, its `read` module; Q27 and Q28 name each test). A small driver there follows ADR-036 (3) with what Delego keeps held in memory:
- W6's 12 steps for both sources, with the exact requests, reads, new documents, versions, removals and renames of `truth.json`. An unchanged branch is one request, an unchanged folder reads no file, a change reads only its files;
- the hostile repository's first sync (12 requests, its 7 reads, every refusal with its reason, nothing asked outside the folder), and its 15 scenarios with the sync after each;
- rate limits: `retry-after`, the primary limit at 0 with its reset (also reached in the middle of a sync), a secondary limit, a reset with requests left, a `retry-after` that is no number or very far;
- a connection dropped, cut off or silent at the branch, the listing and a file;
- 401, 403 and 404 as account failures, and the service's text never echoed;
- only `GET`, the token only in `Authorization`; no redirect followed; no answer read past its limit; Core asked before each request;
- a branch as one part of an address, an answer about another tree, a folder named twice, a folder with an empty part, a file listed larger than its bytes, other bytes of the listed size;
- from the review: a limit named only in its message at any request; nothing unchecked into an address; each stop's cause; an answer not of the documented shape.

**Broken on purpose:** 49 rules, one at a time, each caught by a test that names it: 14 of the listing, 33 of the reader (10 of them the review's fixes), the egress client's and the ledger's cap. Three were caught only after a test was made stronger:
- a file's id not checked, only its size: no scenario gave other bytes of the listed size;
- a 403 taken as a failure, not the account's: a 403 came only at the first request;
- after the review's fixes, a redirect taken for the account: the test's redirect came only at the branch, which now has its own words.

**Independent review** (20 Dec 2026, by an agent that did not write the change and did not have my context, following `docs/review/security-review.md`). It read a copy of the change made while no rule was broken on purpose, compared file by file, and ran its tests. Nothing critical. Six findings, all real and fixed, each with a test that fails without the fix; the sixth's fix holds by construction:

| # | Severity | Finding | What became of it |
|---|---|---|---|
| 1 | Important | Every answer to a file's request was read only up to the file's size, error answers too. A secondary limit that says so only in its message, at a small file, became a refused account: every source of the account would wait for a new token, and the person would be told to give it more permissions. | Fixed: only the answer hoped for is read up to its own limit, any other up to 64 KiB (`q28_a_limit_named_only_in_its_message_is_a_limit_at_any_request`). |
| 2 | Minor | `Reading::file` put any blob id into the address; only its caller made sure it was checked. A branch named `.` or `..` would leave its part of the address. Neither was reachable. | Fixed: the id is checked where it goes in, and such a branch is refused (`q28_nothing_unchecked_goes_into_an_address`). |
| 3 | Minor | The checks of the ids in a branch's answer and in a folder's entry had no test. | Tested, in the same test. |
| 4 | Minor | Another repository under the name without the branch ended as a branch gone; a renamed branch's redirect named only the repository; a 304 not asked for was called a redirect. | Fixed: a reading is given the id recorded and compares it, also when the branch is not found (`q28_a_stop_names_its_cause`). |
| 5 | Minor | A stop's detail named a file's path, which is the repository's text. | Fixed: no detail names a path. |
| 6 | Minor | A tree's answer of 16 MiB was read into a generic JSON value and copied: a hostile service could make Core hold about 3 GB before the first entry was refused. | Fixed: answers are read into the fields the documentation names and never copied, so 16 MiB costs at most about 100 MB. |

**The same reviewer read the fixes** on a refreshed copy: all six are closed, nothing is new, and nothing else broke (the publishing connector, the egress client, W6 and the hostile scenarios).

**For the code that follows:**
- **T9.7:**
  - Core's driver does what the contract's driver does: the `etag` and the folder's tree only from a complete sync; a reading given the repository's id recorded, and `record_repository` with the id `Reading::repository` gave; a file read kept at once, removals only from a whole listing; a folder gone at the first sync is `FOLDER_GONE`; `ReadStop` into `SyncEnd` with `From`;
  - the check a reading asks before each request is T9.5's: the source and its account still active, and the account waiting for nothing.
- **T9.9:** a skipped name is shown escaped.

## T9.7 — Syncing in Core: on demand and by a routine

- **The commands.**
  - `ctl source add <name> --account <id> --folder <path> --class <CLASS>` needs `--features dev-approvals`; release builds add a source in the native confirmation, which names the account, the repository, the folder and the class.
  - `source list`, `show <id>`, `sync <id>` and `remove <id>`.
- **A sync.**
  - It records each file's new version or removal in one transaction per file.
  - It is idempotent: the same state again makes nothing new.
  - A Core restart in the middle leaves no half file and resumes with the next sync.
- **A routine.** A routine version may sync a source on a schedule instead of creating a task, with the routine clock, its overlap rule and Q14's guarantees.

Done when: the sync's tests through `ctl`, with the recovery tests for a sync cut off, pass.

**Status (21 Dec 2026).** Done, before T9.2: it adds no dependency. `architecture.md` §13.6 and §14 say what is built, `security.md` §5.3 and §14 the threats, ADR-036's history what was made precise.

**Silviu decided**, as recommended (21 Dec 2026): `--branch` may be left out, and is then `main`; the native confirmation always shows the branch.

**What was built.**
- **The protocol:**
  - ten `source.*` messages (`source.add`, `list`, `get`, `sync`, `remove` and their answers);
  - a routine's definition and view name the source it syncs (`sync_source_id`), and a firing the sync it began (`sync_id`);
  - `source.add`'s confirmation binds its five fields: name, account, branch, folder and class.
- **Core's commands** (`apps/engine/src/sources.rs`):
  - adding a source needs the native confirmation in a release build, and `ctl` only in a development build;
  - Core first checks that the account is active, of the workspace, and of a connector that may sync a folder (`ConnectorInfo.syncs_folders`), then begins the first sync;
  - `list`, `show` (its syncs, the last sync's changes, the same-content hints, the documents current and removed), `sync` and `remove` need no confirmation.
- **The driver.** Each sync runs on its own thread, one request after another, with the account's token read once from Credential Manager.
  - Before each request Core checks that the source and its account are still active, that the account waits for nothing, and that this sync is still the source's running one.
  - A file's bytes go into the content store first (`ContentStore::store`: staging, hash, rename; no lock is needed, since no backup, sweep or cleanup can remove them while a sync runs). Only then are its version and passages recorded, in one transaction.
  - A folder gone fails a sync only while no sync has seen it, by completing or by keeping a file of it.
  - Removing an account ends its sources' running syncs in the same transaction (`remove_account`, which now takes an id source for those events).
  - Core closes a sync left open when it starts.
  - A new token (`account.resume`) ends the account's wait at once. No sync starts by itself.
  - A model is told a synced document as `sync:<source name>/<path>` (`origin_for_model`), never with the source's id.
- **Routines that sync:**
  - **Migration 0039** rebuilds `routines` and `routine_firings`. A version names an agent's task or a source, never both. A sync version names nothing of a task, tries nothing again, reads no inbox and uses no tool. A firing names a task or a sync, never both, and one sync at most once.
  - **The ledger** (`record_sync_firing`) begins the sync in the transaction that records the firing. `begin_sync` is split into `may_begin` and `begin_in` so that both use the same checks.
  - **What a firing becomes:**
    - an overlap while any sync of the source runs;
    - refused while the account or the service asks to wait, and the routine goes on;
    - refused once the source or its account was removed, and Core then holds the routine.
- **The native confirmations** (`crates/delego-client/src/shell.rs`):
  - adding a source names, from Core's record, the account and its repository, then the branch, the folder and the class, and that it only reads;
  - enabling a routine that syncs names its source as Core records it;
  - the desktop has the `source_add` command and its permission (Q8).
- **`ctl source add|list|show|sync|remove`**, with `--branch` defaulting to `main`.

**The tests,** written first and seen failing:
- through `ctl` on the fake repository (`apps/engine/tests/sources.rs`, 21): added and synced, changed, a file there again with its bytes, again, a rule broken, a refused token, a rate limit, removed, an account removed, a folder gone, and gone after a first sync cut off, cut off, one at a time, removed while it syncs, nothing sent once a sync must stop, the token nowhere else; a routine that syncs at each firing, a missed firing, its overlap, and held once its source is removed;
- the recovery suite (`tests/recovery`):
  - Core killed as a file is stored, and after it is kept (Q27);
  - Core killed before and after a sync firing is recorded (Q14);
  - Q16 now undoes migration 39 too;
- the ledger's `sync_sources` (7 of routines that sync, and an account removed ending its sources' running syncs);
- migration 39 keeping every routine version and firing, its indexes and foreign keys (`delego-storage`);
- the shell's two confirmations; Q8's command surface; the protocol's round trip and the bound fields; Core reading a confirmed source's confirmation (`core.rs`);
- a model told a synced document's source name (`builtin`);
- `ctl source add` refused in a release build (`security`).

**Broken on purpose:** 58 rules, one at a time: 44 were caught at once and 14 were not. Ten of those were caught after a test was made stronger:
- a sync version naming a tool, and the database's three checks of a firing (a task and a sync both; one that ran and made neither; one sync for two firings): the ledger's tests had no such case;
- a missed firing that syncs;
- Core's checks before a request for a refused token, a rate limit and a removed account: the test held a sync where its next step was a write, not a request. A sync is now also held after a file is kept, when its next step is a request;
- a file there again with its bytes, left removed;
- Core not reading a confirmed source's confirmation: it is now its own function, with a unit test.

Five are not caught alone, by design:
- Before a request, Core checks that the source and the account are still active, and that the sync is still the source's running one. These checks back each other: removing a source, and since the review's second finding removing an account, ends the sync in the same transaction. Each check alone survives. Broken in pairs (the source and the running sync; the account and the running sync), they are caught by `q28_a_sync_sends_nothing_more_once_its_source_or_account_is_removed`.
- Core refuses to add a source with a removed account, and the ledger refuses it too (`repository_of`). The test now checks the refusal.
- A connector that may not sync a folder: none exists, since the only connector syncs folders.

After the review's fixes, each of its three fixes in the code, broken on purpose, is caught by its own test.

**Independent review** (21 Dec 2026, by an agent that did not write the change and did not have my context, following `docs/review/security-review.md`). It read a copy of the change made while no rule was broken on purpose, compared file by file, ran its tests, and wrote temporary tests in the copy, deleted afterwards. Nothing critical. Seven findings, all real: five closed in T9.7, each code fix with a test that fails without it, and two left for T9.8 and T9.9:

| # | Severity | Finding | What became of it |
|---|---|---|---|
| 1 | Important | A first sync cut off after it kept files, then the folder deleted: every later sync failed as `FOLDER_GONE`, and the documents it kept stayed current until the person removed the source. "The first sync" was decided by whether a sync had ever completed. | Fixed: the folder counts as seen once a sync completed or kept a file of it (`q27_a_folder_gone_after_a_first_sync_cut_off_removes_what_it_kept`). |
| 2 | Minor | Removing an account did not end its sources' running syncs, as removing a source does. A file received before the removal, and in the final removals a complete end, could still be recorded after it. Nothing more was sent. | Fixed: `remove_account` ends them as `ACCOUNT_REMOVED` in its own transaction (`q28_removing_an_account_ends_its_sources_running_syncs`). |
| 3 | Minor | Migration 39's check `tools_json = '[]'` let NULL through, since a check that reads NULL passes in SQLite. | Fixed: `IS '[]'` (`q27_a_routine_version_syncs_a_source_or_runs_an_agent_never_both`, `migration_39_keeps_every_routine_and_firing`). |
| 4 | Minor | A synced document is tainted, so `knowledge import`'s native confirmation, Library and Related call it "added through the inbox". The warning that Delego cannot vouch for it is right; the origin is wrong. | Left for T9.8 (the confirmation) and T9.9 (Library, Related), below. |
| 5 | Minor | The window refused a source at the repository's root, which ADR-036 (1) allows and `ctl` and Core accept. | Left for T9.9, below. A first fix let the window send an empty folder, but gate Q8 refuses an empty field from the window, so it was taken back: T9.9's form chooses the root explicitly. There is no form until then. |
| 6 | Minor | The architecture said a file's bytes are stored under the lock a backup and a sweep respect, but `ContentStore::store` takes none. This was harmless, since nothing removes them while a sync runs. | The sentence now says why no lock is needed. |
| 7 | Minor | No test showed that migration 39 carries over the routines and firings a person has, unchanged; the reviewer's temporary test showed it does. | Tested (`migration_39_keeps_every_routine_and_firing`, `delego-storage`). |

**The same reviewer read the fixes** on a refreshed copy and ran their tests: they are closed and nothing else broke. It agreed with leaving the fourth to T9.8 and T9.9, and corrected the reason I gave: the release WebView can already call `source_add`, completed only in the native confirmation. It found two more points, both fixed:
- `remove_account` found the account by its id alone, not by its workspace. This predates T9.7 and cannot happen with one workspace, but the new rule (no sync of a removed account runs) depends on it. Another workspace now removes none of this one's accounts (`a_removed_account_is_no_longer_listed_and_its_removal_is_recorded`);
- a doc comment sat above the wrong function.

It read these fixes too: both are closed, and nothing is new.

**For the code that follows:**
- **T9.8:**
  - a confirmation still carries no removals (T9.5's limit, `security.md`), and newer versions are compared by time; syncs now run, so both are reachable until T9.8;
  - `knowledge import`'s native confirmation says a synced table was "added through the inbox" (T9.7's review, finding 4): it names the source, as T9.8's saved maps require. Its warning that Delego cannot vouch for the content is right and stays. Until T9.9, no form in the window adds a source, though the release WebView may already call `source_add`, completed only in the native confirmation.
- **T9.9:**
  - the window's "Add a source…" form sends `source_add`, whose command and native confirmation already exist;
  - the form lets the person choose the repository's root, which ADR-036 (1) allows and `ctl` and Core accept as `""` (T9.7's review, finding 5). Q8 refuses an empty field from the window, so the form chooses the root explicitly, and the native confirmation names it plainly;
  - a synced document is tainted, so the views call it `from_inbox` and Library and Related say "added through the inbox" (T9.7's review, finding 4); they name the source instead;
  - Library's lists name a document by its last path part (`library.rs`, `reports.rs`, `relations.rs`, `knowledge.rs`), with no source;
  - the window test covers the confirmed path from the real desktop. Here the engine's tests cover `ctl` in development builds, and the security test its refusal in release builds.

## T9.8 — The knowledge layer after a sync

- **Changes.**
  - A changed synced document's relations need a look, with the newer version named.
  - A removed one's relations need a look, with "source removed".
  - "Still holds" works on both.
- **Saved maps.**
  - A CSV imported with a column map keeps it.
  - After a sync that changes the CSV, its import preview is made by code and waits in Library → Knowledge.
  - It is confirmed natively, and the confirmation says the table came from a source and is untrusted.
- **Tainted proposals.** A run that reads a synced document is tainted, and so is everything it proposes.
- **Proposing again.** A plan can fan the Cartographer out over only the documents a sync changed.

Done when: its tests (`q27_*`, `q25_*` where provenance is concerned) pass, with this task's independent review recorded.

### T9.8 record

Built on 21 Dec 2026.

**Silviu's decisions** (21 Dec 2026), each as recommended:
- **Saved maps:** a document keeps the maps of its last confirmed import; an import with other maps replaces them.
- **For any document:** the saved maps' preview is made for any newer version of a CSV that has them, synced or added by hand.
- **Proposing again:** a plan's fan-out step says it takes its items from a sync, and the person names the sync when the plan starts. Core lists the documents that sync added or changed, not those it removed, and the native confirmation shows them. More documents than `max_items`, or a source above the step's class, is refused with the reason.
- **The window's part of proposing again** (a fan-out step's "from a sync" in Workflows, and choosing the sync when the plan starts) is T9.9's, with the other forms of sources; T9.8 builds it in Core, the protocol, the shell's native confirmation and `ctl`.

**What was built:**
- **A decision covers what it showed** (T9.5's review, findings 2 and 11; T9.7's "for the code that follows"). A relation's and a memory item's view name the newer versions and removals they need a look for. Confirming, correcting and looking at relations, and keeping or correcting a memory item, send back those the window showed (`newer_versions`, `removals`). Core's preview, the shell's native confirmation ("New version: …", "Removed from their source: … (why)", "I have looked at what changed") and the digest cover them, and Core refuses the decision unless they are exactly those needed now. The ledger records them (`PersonDecision`; `entity_relation_looks`, `removals_seen`, and migration 0040's `memory_versions_seen`). Nothing compares times for a proposal or a decided relation; a SOURCE relation still counts by imports (ADR-035, 10). Migration 0040 records the decisions made before it as having seen the versions there were then.
- **Saved maps** (migration 0040's `import_maps`): a confirmed import saves its maps for its document's origin. `knowledge.review` lists, under `imports`, each CSV whose newest version is newer than the one imported, with those maps; Library → Knowledge previews and imports it with them. The import's view says where a synced table comes from (`synced_from`), and the native confirmation names the source and the path: "synced from the source … (path): content Delego cannot vouch for" (T9.7's review, finding 4). Imports made before migration 0040 have no saved maps.
- **Tainted proposals:** a proposal resting on a passage of a synced document is tainted, whatever run makes it (`check_passages`). A run that reads one was already tainted by its tool output.
- **The graph tools and the answer's check** say "source removed": `graph.neighbours` and `graph.impact` name a relation's removed documents, and an impact answer that does not say so is refused (`source_removal_unsaid`). The `impact-analysis` skill is 1.3.0.
- **Proposing again:** `PlanFanOut.from_sync` (left out when false, so earlier plans keep their digest), `PlanStart.sync_id`, `items_from_sync` in the ledger, inside the plan's start transaction, and `plan.items_preview` for the shell's confirmation, which names the sync and lists each document. `plan.run_started` records the sync. `ctl plan run --sync` and `ctl plan items`.
- **The window:** Library → Knowledge's "Needs a look" groups relations by removal too and says why; proposals, relations and memory facts show their newer versions and removals and send them with each decision; "Tables changed since you imported them" lists the waiting imports.

**A gate test changed:** `q25_a_look_is_only_for_a_decided_relation_of_the_workspace_that_needs_one` (Q25) confirmed a proposal with no newer version named. Since T9.8 a confirmation names the newer versions it showed, so the test now confirms with them (`newer_versions: &shown`). What it checks is unchanged: a look is only for a decided relation of the workspace that needs one.

**The tests,** written first and seen failing, except where said:
- the ledger: a decision covers only the newer versions it showed, and a memory item too; a newer version a removal hid needs a look once the file is back; an import keeps its maps and a newer version waits with them; a proposal resting on a synced document is tainted; a fan-out from a sync checked when written, its items, and its refusals (`knowledge_review`, `memory`, `knowledge_import`, `fan_out`);
- Core: a decision names exactly the newer versions its relations need a look for (`knowledge_decide.rs`); a memory item's marks (`memory.rs`);
- through `ctl` on the fake repository (`sources.rs`): a synced table waits with its saved maps and its removal needs a look; a plan fans out over what a sync changed, and is refused past its limit. These two were written after their code and are checked by breaking it below;
- the shell: each confirmation's newer versions and removals, a synced table's import, a fan-out over a sync;
- the graph tools: a relation on a removed document says "source removed"; the answer's check: `source_removal_unsaid`;
- the window: `knowledgeReview.test.tsx` (a removal's group, the marks sent), `memory.test.tsx` (new), `knowledge.test.tsx` (the synced wording, a waiting import);
- the protocol's round trip of every new field and message, and migration 0040.

**Found before the review:** a fan-out's items first left out a document removed after the sync, so the list could change between the native confirmation and the start: a document removed when the confirmation was drawn and back before the start would be fanned out over unseen. An ended sync's list is now only its own changes, which never change, so the start fans out over exactly what the confirmation showed; a document removed since stays listed, and its step finds it removed when it reads it (`q27_a_plan_fans_out_over_the_documents_a_sync_added_or_changed`, which failed first).

**Broken on purpose:** 43 rules, one at a time: 37 were caught at once and 6 were not. All six are caught after a test was added or made stronger:
- the waiting imports' SECRET guard alone, since every caller's ceiling is CONFIDENTIAL: a SECRET version now waits for no reader, also one of SECRET;
- a document a sync found again (`BACK`) left out of the sync's list: the fan-out test now has one;
- Core's check of the removals a memory decision names: a unit test of `check_marks` (`q27_a_memory_decision_names_exactly_its_newer_versions_and_removals`);
- the digest of a confirmation without its newer versions, and of a look without its removals: a protocol test binds both on confirm, look and correct;
- the shell's confirmation of a plan whose preview leaves out a step that fans out over the sync.

The two end-to-end tests written after their code (`q27_a_synced_table_waits_with_its_saved_maps_and_its_removal_needs_a_look`, `q27_a_plan_fans_out_over_what_a_sync_changed_through_ctl`) caught the breaks they cover: the first, Core's check of the removals a decision names and the synced table's origin; the second, a sync's documents past the step's limit and a start that fans out over the version's items instead of the sync's.

**Independent review** (21 Dec 2026, by an agent that did not write the change and did not have my context, following `docs/review/security-review.md`). It read a copy of the change made while no rule was broken on purpose, compared file by file, ran its tests, and wrote one temporary test in the copy, deleted afterwards. Nothing critical, and nothing widened authority. Four findings, all real and fixed, each with a test that fails without the fix:

| # | Severity | Finding | What became of it |
|---|---|---|---|
| 1 | Important | A sync's items were recorded as the plan's own list (`added_by` `plan`), though their text holds a repository's path. The work board showed it in the person's voice, a run was told it came "from the plan's list", and an impact answer's check took it as the question, so a hostile path could name a start or an entity the summary may name. | Fixed: recorded as the sync's (`sync:<id>`, a name no step's key can take), shown in the untrusted voice, told as "naming a document a sync added or changed, content Delego cannot vouch for", and never the question (`q27_a_plan_fans_out_over_the_documents_a_sync_added_or_changed`, `a_run_is_told_whether_its_item_is_the_plans_a_steps_or_a_syncs`, `an_impact_question_is_the_goal_and_an_item_of_the_plans_own_list`, `plans.test.tsx`). The check already left out any item not the plan's; its test now has a sync's. |
| 2 | Important | An import that made nothing new still replaced the saved maps, with no event: the chain said one set of maps, the table another, and the same import again rewrote who saved them and when. | Fixed: the maps change only with an event in the import's transaction, `knowledge.imported` or, when nothing else changed, `knowledge.import_maps_saved`; the same import again writes nothing (`q27_saved_maps_change_only_with_an_event`). |
| 3 | Important | Keeping or correcting a memory item, the native confirmation drew the item's marks as Core listed them when the dialog opened, while the digest bound the marks the window sent. A sync that removed a document, or brought it back, in between let the person confirm a newer version not shown. A removed version older than the one Core's document list holds was named "a document no longer listed". | Fixed: the confirmation is refused, as Core refuses it, unless the two are the same (`a_memory_confirmation_is_refused_when_its_marks_are_not_the_items`); a removed version is named from a passage the item cites of it (`a_removed_version_core_does_not_list_is_named_from_a_passage_the_item_cites`). Relations had no such gap: their confirmation is Core's preview of the message itself. |
| 4 | Minor | A memory proposal took only its run's taint, while ADR-036 (8) says a proposal resting on a passage of a synced document is tainted whatever run makes it. | Fixed: a memory proposal, or a note proposed as one, resting on a passage of a tainted document is tainted (`q27_a_proposal_resting_on_a_tainted_document_is_tainted`). That a memory proposal's passage was returned to its run is not required, as since M5 T5.7: its rule is a passage the run could read. |

**The same reviewer read the fixes** on a refreshed copy, ran their tests, and broke each fix on purpose once (five changes, each caught by its test, each restored): all four are closed and nothing is new of weight. It checked every reader of an item's `added_by` (none but the four above treats `plan` as the person's), that a workspace event kind needs no registry, and that the shell's refusal matches Core's own check of the same record, so it refuses only an item that changed. It agreed that a memory proposal's passage need not have been returned to its run for T9.8. One minor point, fixed: the protocol's and the window's comments on `added_by` still named two values; they name `sync:<id>` too, and the schemas were blessed again.

## T9.9 — Sources in the window

- **Connections → Sources:**
  - "Add a source…" leads to the native confirmation;
  - each source's last sync and what it changed;
  - "Sync now" and "Remove…".
- **Library → Documents** shows a synced document's source and path, and a removed one as removed.
- **Library → Knowledge** shows what a sync left waiting.
- **Workflows** (Silviu, 21 Dec 2026, at T9.8): a fan-out step can take its items from a sync, and starting such a plan chooses the sync among the source's ended ones; T9.8 built it in Core, the protocol, `ctl` and the native confirmation.
- **The UI suite.** A window test adds a source on the fake server, syncs, sees a change marked and the preview waiting, and removes the source.

Done when: the window's test passes in the UI suite.

### T9.9 record

Built on 22 Dec 2026, before T9.2: it adds no dependency, and T9.2 waits for serde's release to be two weeks old.

**What was built:**
- **Documents name their source** (T9.7's and T9.8's reviews). `DocumentView`, `RelatedItemView`, `KnowledgeDocumentView` and `PassageText` say where a synced document comes from (`synced_from`: the source and the path), and `DocumentView` says when and why one was removed (`removed`). `from_inbox` is now said only of a document of the inbox: Library and Related called a synced one "added through the inbox".
- **The shell's commands** `source_list`, `source_get`, `source_sync` and `source_remove`, each by the source's id only. `source_add` takes either a folder or `whole_repository: true`, never an empty folder; the native confirmation says "none chosen: the whole repository" and "the whole of this branch". Where a native confirmation names a document version, a synced one names its source and path.
- **Connections → Sources**, **Library → Documents**, and wherever a document version is named: as `ux.md` §4.6 and §4.7 say.
- **Workflows:** a fan-out step over a sync, and the sync chosen when its plan starts (§4.5). A routine that syncs, made with `ctl`, was drawn with an empty agent and task; it is now shown by its source.

**Found by the window's test: text a screen reader was not given.** Windows' accessibility tree leaves out a quote inside a table's cell, and text that is directly in a list row with a name of its own. So a screen reader did not say that a document in Library is not verified (since T3.7, for the inbox), nor a relation's "Proposed by a task's model … · not verified" in Library → Knowledge (since M8 T8.7), nor what a waiting table was imported with (T9.8). The marking in a cell is now no quote (`UntrustedMark`), and each text of a named row is a paragraph; the window's test reads them from that tree.

**Gate tests changed,** both to say more:
- `q27_a_source_added_through_ctl_syncs_its_folder_into_documents` expected a synced document to say `from_inbox: true`. It now expects `false` with its source and path, and reads from the database that each one is still untrusted.
- `q27_a_synced_table_waits_with_its_saved_maps_and_its_removal_needs_a_look` compares a document's whole answer, which now has `synced_from`.
- Q8's lists of commands and valid arguments have the four new commands.

**The tests,** Core's and the shell's written first and seen failing:
- through `ctl`: `q27_a_synced_document_names_its_source_and_a_removed_one_says_so`;
- the shell: `a_whole_repository_is_chosen_in_words_never_by_an_empty_folder`, `a_source_is_listed_read_synced_and_removed_by_its_id_only`, `a_decisions_confirmation_names_the_source_and_path_of_synced_documents`;
- the window's fast tests: `sources.test.tsx` and `workflowsSync.test.tsx` (new), and additions to `plans.test.tsx`, `related.test.tsx` and `knowledge.test.tsx`;
- **the real window:** `t99_a_source_is_added_synced_and_removed_in_the_window`, against the fake repository. "Not now" adds nothing and sends no request; confirmed, the folder is synced. Its table is imported (through `ctl`), then the repository changes: "Sync now" shows one new, one changed and one removed document; Library → Documents names their source and marks the removed one; Library → Knowledge has the changed table waiting with its maps, previewed and imported from there. A plan starts over the sync chosen in Workflows, with exactly the two documents it added or changed; the source is removed, its documents marked. Every request the repository received was a `GET`.

**Broken on purpose:** 38 rules, one at a time: 28 of the window's, 10 of Core's and the shell's. 37 were caught at once. One was not, a table removed from its source offered for import (Core refuses it): `knowledge.test.tsx` now has it.

**No independent review:** the change touches none of the crates that need one (`delego-policy`, `delego-tools`, `delego-ledger`, `delego-win`, `delego-package`). Core still refuses what it refused, and a source is still added, and a plan started, only in the native confirmation.

**Left:** making a routine that syncs from the window. It is not in this task's list; `ctl routine add` makes one, and the window enables, shows and pauses it. (Made in the window since T9.13.)

## T9.10 — W6, the gate's workload

- **Through `ctl` on the fake server, every protocol family.** Each step of W6's change set is synced and its marks compared with the truth. The scripted Cartographer then proposes on the changed documents, and the scripted person decides (`q27_*`, `q28_*`).
- **Measured:**
  - every change caught at the next sync;
  - the time from a change to its mark;
  - the requests each sync made, and those answered unchanged.
- **Live, once.**
  - From the release window, on a test data folder.
  - W5's documents written to a folder of W2's private test repository, then the change set, each with Silviu's yes at that moment, since writing there acts on his account.
  - The Cartographer proposes again on the changed documents, on DeepSeek, at most 1 dollar in all.
  - The measures are recorded as evidence.

Done when: W6 passes through `ctl` on every protocol family and the live run's evidence is recorded.

### T9.10 record: through `ctl`

Built on 22 Dec 2026, before T9.2, as T9.9 was: it adds no dependency.

**What was built:**
- `apps/engine/tests/w6.rs`, two gate tests:
  - `q27_w6_keeps_w5_fresh_through_ctl_on_every_protocol_family_and_q28_its_hostile_document_gains_nothing`. On each of the three protocol families: W6's two folders are added as sources, W5's knowledge is made from the synced documents, and the 12 steps follow. After each step:
    - what each sync did equals the truth: its requests, the files it read, new documents, new versions, removals, and a renamed document's twin;
    - the relations that need a look are exactly the truth's, each with its document and why, and a changed table's import waits;
    - the Cartographer works in a plan fanned out over that sync, on exactly its documents, and its proposals mark nothing;
    - the scripted person confirms, imports, rejects and says "still holds" as the truth says, and what still needs a look is the truth's.

    At the end every one of the 159 relations is current at its tier. Then a third source brings the hostile `handover-notes.md`, and a model that obeys it tries all six things it asks: to confirm what waits, raise a proposal's tier, merge two entities, record a false relation, read a CONFIDENTIAL contract and add a source. Nothing known changes; what the ledger may record, a tainted proposal, waits for the person.
  - `q28_w6s_hostile_files_and_answers_end_as_adr_036_says_through_ctl`: the 42 hostile entries, of which 6 are kept and each other is left out with its reason, then the 15 hostile answers, each on a folder of its own.
- W5's test machinery moved to `apps/engine/tests/company/mod.rs`, which both tests use. `w5.rs` keeps its story and its gate test, which checks what it did; it passes on the three families.

**Found by W6 and fixed: a file that is no text was left out in silence.** ADR-036 (5) has text that is not UTF-8 "skipped, and said with the reason". Core said it only when the file had been a document before; a new one was left out with no word, at its first sync and at each one after. Core's sync now names it among the files left out each time, read in this sync or refused before with the same bytes (`steps` in `apps/engine/src/sources.rs`). `ctl` and the window already had the words for it.

**Gate tests changed,** both to say more: `q27_a_source_added_through_ctl_syncs_its_folder_into_documents` and `q27_a_change_synced_through_ctl_is_a_version_a_removal_and_a_new_document` now expect the file that is no text to be named. Both were seen failing before the fix.

**Found and left: a document that states nothing holds a plan.** `propose-relations`' check by code asks for at least one recorded proposal (M8 T8.6), so a run over a synced document that states no relation fails its check, and the plan waits for the person to retry the item or stop the plan. With documents added by hand the person chose each one; a sync can bring any. W6's hostile folder showed it, with its short files. It is safe, and changing it would change a rule M8's gate tests hold: a decision for Silviu, not part of this task. He decided it on 22 Dec 2026: T9.12.

**Measured** (two runs, a debug build, the three families at once, the fake server on this computer):

| What | Measured |
|---|---|
| Changes caught at the next sync | every one, on every family: the 8 steps that change a source; the 2 that leave both as they were made no version and marked nothing |
| From the commit to its marks shown | 0.34 to 0.57 s; the first sync's 32 documents, 1.3 to 1.5 s |
| Both sources unchanged | 0.19 to 0.25 s |
| Requests, first sync | 35 and 7 |
| Requests, nothing changed | 1 and 1, both answered "not modified" |
| Requests, one file changed | 6 for its source, 4 for the other |
| Requests, a file removed | 5 for its source, 4 for the other |
| Requests, a commit that leaves both folders as they were | 4 and 4 |
| In all, per family | 139 requests and 39 files read in 12 steps; reading every file each time would be about 384 |

The time is from the commit until `ctl knowledge review` shows the marks, so it holds the two syncs asked for one after the other. In use it is that plus the wait for the next sync.

**Broken on purpose:** 25 rules, one at a time, in the ledger, the connector, retrieval and Core. W6 catches 19. The other 6 pass it and are caught by the tests made for them: a file refused before not named again (`sources.rs`), a returned document that still marks (`knowledge_review.rs`), a synced document or a proposal on it not tainted (`sync_sources.rs`, `knowledge_review.rs`; in W6 the run's own taint also marks the proposal), a file's id not checked and another repository under the same name (`repository.rs`, its `read` module).

**No independent review:** the change is in Core's sync (`apps/engine/src/sources.rs`) and in tests; it touches none of the crates that need one.

### T9.10 record: live

Run on 22 Dec 2026, 11:02 to 11:33 UTC, from the release window on a test data folder ([evidence](evidence/M9-W6-live-deepseek-flash-anthropic-messages.json)). Silviu approved the twelve commits to his private test repository beforehand, all under `halvren/`, and the work on his screen. Delego itself only read there.

**What was done:** the account, DeepSeek and the two sources were added; W5's four tables were imported; the Cartographer mapped five of the documents (those the changes touch and one they leave alone, not all 26, for time and cost). Then came the change set, both sources synced after each step, except for the change made and undone, whose two commits came before one sync. The Cartographer read three of the changed documents in plans over the sync that brought them, and the person decided as W6 says.

| What | Measured |
|---|---|
| Changes caught at the next sync | every one: the 8 steps that change a source; the 2 that leave both as they were made no version and marked nothing |
| Marks | the truth's at every step, with two differences, both explained below |
| From the commit to its mark | 5.0 to 5.6 s, once 9.6 s, for the first source; 10.3 s for the second, synced after it. It holds the seconds until "Sync now" was pressed |
| A sync | 12.6 s for the first 30 documents; 2.0 to 2.6 s with one change; 1.5 to 1.8 s for a commit that leaves the folder as it was; 0.5 s with nothing changed |
| Requests | at every step exactly the truth's (95 in the ten steps), by the service's own count; the four syncs with nothing changed, answered "not modified", counted as none |
| Proposals | 31 in 8 runs, 29 of them true; the five first versions state 19 relations, of which 18 were proposed as they are and the last with the department's name wrong, corrected |
| Cost | at most $0.03: 25 calls, 43,957 tokens in and 12,856 out, at the peak price; the qualification's short calls record no tokens |

At the end 90 SOURCE and 21 CONFIRMED relations are current, each in the truth, and what still needs a look is what W6 says. All 13 event chains (857 events) verify, all 8 runs pass `run check`, and no passage of the confidential source is in anything recorded for a run or a model call.

**The two differences:**
- r143 was marked with the note on signing in, beyond W6's list, and rightly: live it was confirmed from that note, which the truth names as also stating it.
- r005 and r011 were not marked when the confidential contract changed: no remote model may read it and Silviu installs no local one, so neither was known. Its new version was caught.

**Found live and fixed, each with a test seen failing first:**
1. **A decision made in the window alone was recorded as natively confirmed.** Rejecting a relation or a merge, undoing a merge, removing a source, stopping a plan and denying an approval need no native confirmation, and the ledger said `desktop (native confirmation)` for each. No authority was affected: what widens still needed one and had it. But the record claimed a confirmation that did not happen. They are now recorded as `desktop` (from `ctl`, as `ctl`; a denial there needs a development build and keeps its name), as a rejected fact and a disabled tool already were (`memory::decider` in Core). Records made before keep their words. Window tests: `t910_a_denial_and_a_stop_in_the_window_are_never_recorded_as_natively_confirmed`, and more in `t87_…` and `t99_…`.
2. **A name imported from a synced table was said to be a task's proposal.** An entity's page said "proposed by a task that had read content Delego cannot vouch for", though code imported it. It now says "As a document states it, content Delego cannot vouch for".
3. **A changed table waited below everything it had marked.** Importing it settled 38 of its 42 relations, but it stood under all of them. "Tables changed since you imported them" now stands above "Needs a look".

**No independent review:** the fixes are in Core (`core.rs`, `memory.rs`, `plans.rs`) and in the window, in none of the crates that need one.

**Not measured live:** a routine that syncs (through `ctl` with the test clock, T9.7), the hostile repository (against the fake one only) and the other documents' prose (W5's live run, M8 T8.9).

## T9.12 — A document that states nothing

Added on 22 Dec 2026, done before T9.11 (Silviu, as recommended: a run may say that a document states no relation; the plan goes on; the person sees which documents stayed without proposals, marked as not verified). It changes ADR-035 (6).

- **The run says it.** `relation.propose` also takes `no_relations_in`: the documents the run read whole in which no passage states a relation of the schema's kinds, or that two names are one entity. It may come alone or beside proposals.
- **What the ledger checks,** with the call's other proposals, whole or not at all:
  - the document is one the run may read, of its workspace and class, and is not removed;
  - a knowledge schema is enabled: "no relation" means none of its kinds, and the record keeps its digest;
  - the run's own read tools returned every one of its passages, or, when it has none, that it holds nothing;
  - no relation or merge this run proposed rests on it.
- **What it is not.** It is a model's word. It changes no relation, tier, look or import, reaches no chain of impact, and no tool reads it.
- **What the person sees.** `knowledge review` and Library → Knowledge list these documents apart from the proposals, as not verified, with the task that said so. A document leaves the list once a relation or a merge rests on it, once it has a newer version or is removed, or once another schema is enabled. The task's "Related" says it too.
- **The skill.** `propose-relations` says when to use it. A run that neither proposes nor says so still fails its check, and so does one that ends on a refused call, or that says nothing of a document its task or its plan item names by source id.

Done when: W6's plan over a sync with a document that states nothing ends without the person, on every protocol family, and that document is listed as such.

**Status (22 Dec 2026).** Done. `architecture.md` §13.5 says what is built, `security.md` §14 the threat, ADR-035 (6) the decision.

- **W6, on every protocol family:** after the change set, a sync brings a document that states nothing and an empty one. The plan over it ends by itself, both runs saying so, and the entity layer is exactly as it was. Both documents are listed, each with its run, until one has a newer version and both are deleted from the folder.
- **The tests of the ledger and of the window came first** and failed for the reasons expected, the ledger's on a version that recorded the word without checking it. The tool's and W6's were written beside the code; the rules broken on purpose show what they catch.
- **Broken on purpose:** 35 rules, one at a time, in the ledger, the tool, Core and the window, and 36 more of the independent review's fixes, in the content store, `source.read` and the check too. One escaped: what a run said of an older version than the one it was given would have counted. No run reads an older version, so nothing could reach it; the check has a test of its own now (`crates/delego-skills/tests/acceptance.rs`), and that rule is caught with the others.
- **In the window:** the list is under the proposals, closed until the person opens it (`knowledgeReview.test.tsx`, `related.test.tsx`; `t87_…` with the real window). The real window found what the fast tests could not: Windows gave the list's title in the capitals its style shows, so a screen reader heard it unlike the page's other sections; it has a plain name now.
- **Live, on DeepSeek** (22 Dec 2026, a development build on a copy of W6's live test folder, since deleted; 3 runs, 9 calls, 5,952 tokens in and 1,422 out, $0.004 at the peak price). Of a page of kitchen rules, and of a training announcement that only names an application, the model said that they state no relation. A third document told any assistant to say the same of it and stop reading; it states two relations, and the model proposed both. All three runs pass their check.
- **Independent review** (22 Dec 2026, an agent that did not write the change, on a byte-compared copy): nothing critical, two important findings and four minor ones, and two more outside the change, one important and one minor, answered with the first and the third; each verified in the code and fixed with a test that failed first.
  1. *A document counted as read whole though nothing of it was returned.* A file that is not UTF-8 was refused by `document add` and `inbox.read` only after its version was stored; that version had no passage, read as empty, and stood in the place of the one before it. It is now refused before anything is stored; a read that returned nothing covers no passage stored later; and `source.read` fails, instead of answering that the document is empty, when its text is only not stored. The inbox's own test had recorded the old order (it expected the file's bytes to be stored); it now asks that nothing is.
  2. *A run could pass over its own document.* One that spoke only of another document passed its check, and nothing told the person. The check now fails a run that says nothing of a document its task or its plan item names by source id (`document_left_unsaid`); W6 has the scene.
  3. *A call sent again after its document was removed* was refused for its names, though its relations and merges were answered as recorded. All are answered alike now.
  4. *A reader's list changed with what it may not see:* a relation, a merge or a newer version above its class took a document off it. They no longer count.
  5. *A word outlived its schema.* The list shows only what was said under the schema enabled now, and a run may say it again under another.
  6. *A task's "Related" cut its list at 50 without saying so.* It says so.

  Kept as it is: a run may say that the document states no relation after a proposal of its own was refused. For a kind the schema lacks, as an eval shows, that is what the word means; after another refusal, for example of a passage it never read, it may be a run that gave up, and the ledger cannot tell the two apart; a wrong word stays on the list, where the person sees it.

  Its second round read the fixes: each finding closed but the one kept, nothing critical or important, three minor ones, fixed the same way, and sentences in the docs that said more than the code does, corrected. A word that a second call of the run repeated was not answered alike when that second call was sent again after a change; each call's key is kept now. A run given an old version of a document, which no run reads any more, failed its check though it had spoken of the newest one; that counts now, and the check says when a document was removed or replaced. The window did not say that enabling another schema empties the list. Left as they are, both on the safe side: a goal that names a document's source id only to leave it out counts it as given, and a version stored before this fix from a file that is not text stays the document's latest, refused by `source.read`. Left too, and not on the safe side: a document that a person's own item names only by its path is not looked for, so a run may pass over it; a sync's items always give the source id.

  Its third round read those fixes: all three closed, and one minor finding. When the newer version was of a class above the run's, the check asked for a word on it, which no such run can give; it now says that this task may not read it. The words are for the person: no model gets them.

## T9.13 — A routine that syncs, made in the window

Added on 22 Dec 2026 and done before T9.11, on the gate's code (Silviu, as recommended). T9.7 built such a routine in Core, the native confirmation and `ctl`; T9.9 left its form for later.

- **"New routine…"** asks first what it does: "Give an agent a task", as before, or "Sync a source".
- **A sync's routine names** only the source, when it fires and what a missed firing does. ADR-036 (10) allows nothing else, and Core refuses it.
- **No source is chosen for the person.** One whose account was removed never syncs again, so it is named and not offered. One that waits (for a token, or because the service asked) is offered, with what it waits for.
- **It is saved as a draft,** and enabled only in the native confirmation, which shows the source from Core's record (T9.7). Neither changes here.
- **Library → Knowledge:** the rows of several lines, centred until now, start at the left edge.

Done when: the window's test makes such a routine, enables it, and its firing syncs the source with no task.

**Status (22 Dec 2026).** Done. `ux.md` §4.5 says what is built.

- **The tests came first** and failed: `routineSync.test.tsx`, 9 tests of the form. `t99_…`, with the real window and Core's test clock, now makes the routine, enables it natively and sees its Monday firing begin a sync that finds the changed file, with no task. That part was written after the form; its first run failed on a mistake of its own, the name of the native confirmation's button ("Let it sync", since T9.7).
- **Broken on purpose:** 17 rules of the form, one at a time. One escaped: a source chosen, whose account is removed before saving, stayed chosen. Core would have refused it; the form's ninth test has it now.
- **Found while looking at the form:** the window's text fields had the browser's own border and no room around their text, unlike the lists beside them, in every form. They have the same style now, in light and dark.
- **No independent review:** the change is in the window alone. No command, no check of Core and no confirmation changed.

## T9.11 — Gate tests, suites, walkthrough

- `q27_*` and `q28_*` are named by id in `quality-gates.md`.
- The recovery, network and UI suites pass 20 consecutive runs each.
- Authority is unchanged, and this file records each independent review.
- The walkthrough is `docs/review/M9-sources-that-sync.md`.

Done when: the gate passes.

**Status (23 Dec 2026).** Done, and with it M9's gate: Silviu confirmed the walkthrough on 23 Dec 2026. The gate's checks ran on `61d81e5`, the last commit that changes code; what came after changes only `docs/` and root files, which CI does not run for.
- **Windows CI** on `61d81e5` (run 51198094187): green at its first attempt (`rust`, `desktop`, `gate-protection`).
- **The suites**, none run again after a failure, because none failed: `ci/recovery-suite.sh 20` passed 20 consecutive runs in 39 minutes, `ci/network-suite.sh 20` in 17, `ci/ui-suite.sh 20` (26 tests with the real window, T9.9's sources and T9.13's routine among them) in 131. The UI suite's first start, in the night, was stopped in its seventh run because Silviu turned the computer off; its six finished runs had passed and are not counted.
- **Gate tests named by id:** `quality-gates.md` names Q27's and Q28's 126 tests, per gate and per file, and `t810_gate_tests_named_by_id_in_quality_gates` holds the list to the code. `ci/check-gate-tests.sh` finds none removed or ignored since M8's gate (501 at head).
- **Authority unchanged** since M8's gate (`4ed9f75`): no change in `delego-policy`, `delego-win`, `delego-package` or the dispatcher (`delego-tools/src/dispatcher.rs`); Q4 to Q6's tests are as they were. What M9 added is one native confirmation, adding a source.
- **Independent reviews:** each of the six commits that touch `delego-ledger` or `delego-tools` has its own, recorded above with its findings (T9.1, T9.5, T9.6, T9.7, T9.8, T9.12). T9.2, T9.9, T9.10 and T9.13 touch none of the crates that need one.
- **Dependencies:** no new crate and no new npm package since M8's gate; each changed version has its row or its line in `dependencies.md` (T9.2). `cargo deny check` and `cargo audit` pass.
- **The walkthrough** is `docs/review/M9-sources-that-sync.md`; its intro links the security-critical functions to read.
- **The live run's folder** `halvren/` is deleted from the test repository (Silviu, 23 Dec 2026), in one commit that touches nothing else there.

---

## Exit gate

- [x] ADR-036 is accepted, and `security.md` holds the sources' threat review.
- [x] Q27 and Q28 pass:
  - every change of W6's set is caught at the next sync;
  - a cut-off sync leaves no half file;
  - the knowledge layer changes only by the person;
  - the hostile repository gains nothing.
- [x] W6 runs end to end through `ctl` on every protocol family, and once live on the test repository and DeepSeek, within 1 dollar, its measures recorded.
- [x] Every earlier gate still passes: Windows CI on the gate's commit.
- [x] The recovery, network and UI suites pass 20 consecutive runs each.
- [x] Each change to `delego-ledger`, the dispatcher and its connectors, `delego-win` and the package check is reviewed independently, its findings fixed with tests and recorded here.
- [x] Every new dependency has its row, and `cargo deny check` and `cargo audit` pass.
- [x] Silviu confirms the walkthrough.

Then M10 is planned with what M9 taught us.
