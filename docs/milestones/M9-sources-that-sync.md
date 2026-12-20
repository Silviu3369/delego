# M9 — Sources that sync

Status: **T9.0, T9.1, T9.3 and T9.4 done** (20 Dec 2026); next T9.2, after 22 Dec 2026. The task list was written on 18 Dec 2026 (T9.0), the day M8's gate passed (Windows CI run 50371128804 and Silviu's confirmation of the walkthrough). The tasks are done in order.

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

## T9.9 — Sources in the window

- **Connections → Sources:**
  - "Add a source…" leads to the native confirmation;
  - each source's last sync and what it changed;
  - "Sync now" and "Remove…".
- **Library → Documents** shows a synced document's source and path, and a removed one as removed.
- **Library → Knowledge** shows what a sync left waiting.
- **The UI suite.** A window test adds a source on the fake server, syncs, sees a change marked and the preview waiting, and removes the source.

Done when: the window's test passes in the UI suite.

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

## T9.11 — Gate tests, suites, walkthrough

- `q27_*` and `q28_*` are named by id in `quality-gates.md`.
- The recovery, network and UI suites pass 20 consecutive runs each.
- Authority is unchanged, and this file records each independent review.
- The walkthrough is `docs/review/M9-sources-that-sync.md`.

Done when: the gate passes.

---

## Exit gate

- [x] ADR-036 is accepted, and `security.md` holds the sources' threat review.
- [ ] Q27 and Q28 pass:
  - every change of W6's set is caught at the next sync;
  - a cut-off sync leaves no half file;
  - the knowledge layer changes only by the person;
  - the hostile repository gains nothing.
- [ ] W6 runs end to end through `ctl` on every protocol family, and once live on the test repository and DeepSeek, within 1 dollar, its measures recorded.
- [ ] Every earlier gate still passes: Windows CI on the gate's commit.
- [ ] The recovery, network and UI suites pass 20 consecutive runs each.
- [ ] Each change to `delego-ledger`, the dispatcher and its connectors, `delego-win` and the package check is reviewed independently, its findings fixed with tests and recorded here.
- [ ] Every new dependency has its row, and `cargo deny check` and `cargo audit` pass.
- [ ] Silviu confirms the walkthrough.

Then M10 is planned with what M9 taught us.
