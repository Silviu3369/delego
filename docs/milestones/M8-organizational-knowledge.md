# M8 — Organizational knowledge, step one

Status: **gate passed on 18 Dec 2026** (Windows CI run 50371128804 on 7a367f7, and Silviu's confirmation of the walkthrough); M9 is next. The task list was written on 11 Dec 2026 (T8.0), the day M7's gate passed (Windows CI run 48836232362, the clean-machine run 48836608958 and Silviu's confirmation of the walkthrough).

## Goal

M8 is the first milestone of expansion by evidence (`architecture.md` §21): one capability, with a use case, a threat review, contract tests and a gate. Silviu chose (11 Dec 2026) the first step of `ideas.md` I-15: organizational knowledge for one person, still local.

Delego learns how the parts of an organization depend on each other: its systems, processes, departments, people, suppliers and contracts. It learns this from the organization's own documents and structured data. It then answers questions about that structure with the sources each step rests on, and says what the sources do not give. The use case is W5, the IT dependency map of a synthetic company (`architecture.md` §1.5). Its question: "if server X fails, which processes and departments are affected, which suppliers and contracts apply, and who is responsible?"

The principle stays I-15's: Delego is a system of verified sources and relations in which the model reads and proposes. It is never an oracle that "knows" the company. Every relation has one of three tiers:
- **SOURCE**: read by code from structured data, resting on its row.
- **INFERRED**: proposed by a model, resting on a passage the model read. A hint only.
- **CONFIRMED**: kept by the person.

Authority does not change. The policy, approvals, grants, data classes, localities and the native confirmations of ADR-012 stay as M7 left them. M8 adds two built-in tools: `relation.propose` (R2, local, like `memory.propose`) and `graph.neighbours` (R1). It adds no connector and no new way for anything to leave the computer. Delego stays one person on one computer: teams, identities and permissions per source are I-15's step 2, not M8.

## Built on M7 and earlier

- **Documents** (T2.16, T3.7): versioned, with a data class each. Delego reads `.md`, `.txt`, `.csv` and `.json` files and splits them into passages for retrieval (`delego-retrieval`: paragraphs of at most 1,200 bytes). A CSV row is not a passage of its own, so a SOURCE relation rests on its document version and row number, which the import reads itself (T8.5).
- **Curated memory** (ADR-017, M5 T5.7, T5.8):
  - `memory.propose` (R2, local) only proposes;
  - the person keeps, corrects or rejects in Library → Memory, through the native confirmation;
  - facts are superseded and expire, and "Needs a look" shows a fact whose document changed.
  Relations follow the same rules, in batches.
- **The relationship view** (ADR-020, M7 T7.13):
  - the `relations` table (migration 0034), projected from the event log;
  - at most 2 steps and 50 relations, with SECRET items and other workspaces left out;
  - measured at 12.2 ms on 10,000 runs.
  No model-proposed relation exists yet; M8 adds them, labelled with their tier.
- **Checks by code** (`delego-skills::acceptance`, `evals`): every citation resolves to a passage the run itself read; W3's table is checked cell by cell.
- **Plans and fan-out** (ADR-034, M6): one task per document, at most 3 at once, for read-only steps.
- **Skill evals as real runs** against a scripted model (`apps/engine/tests/skill_evals.rs`), and the W1 to W4 harnesses on the fake server of every protocol family.
- **Gate Q22**: no workload words in the core crates.

## Words

- **Entity.** One thing of the organization, of a kind: a server, an application, a process, a department, a supplier, a contract, a person. It has a name, the other names it is known by, and the sources that state it.
- **Kind.** What an entity or a relation is. Kinds are declared in a **knowledge schema**, a versioned file the person adds and enables, as a skill is. They are never in code. The core crates know entities, relations, kinds and tiers, not servers or suppliers: Q22 is extended to W5's kinds (T8.4).
- **Relation.** A typed link between two entities, for example `RUNS_ON`, `SUPPORTS`, `OWNED_BY`, `DEPENDS_ON` and `SUPPLIED_BY` in W5's schema. Each has its tier and its source: a row or a passage, at an exact document version.
- **Tier.** SOURCE, INFERRED or CONFIRMED, as above.
- **Ground truth.** The synthetic company's true entities and relations, written by hand with its documents. Only tests read it, to measure.
- "Citation" is a Q22 word. In code a relation **rests on** its source (`source_refs`), as a memory item does.
- These relations are not the relationship view's (M7 T7.13). Core projects those from its own records of runs; these are the organization's, proposed and confirmed. ADR-035 decides how the two are stored and shown side by side.

## How to work in M8

As in M7:
- **Tests first** for every invariant. The ground truth is written before the code it measures (T8.3).
- **One task at a time**, each commit naming its task.
- **`bash ci/check-all.sh`** before every commit. The commit goes ahead only on its `exit 0`.
- **Independent review.** Each change to `delego-policy`, the `delego-tools` dispatcher, `delego-ledger`, `delego-win` and `delego-package` is reviewed by an independent agent, following `docs/review/security-review.md`. The two new tools are built-in tools behind the dispatcher. M8 should need no change in `delego-policy`. If one seems needed, stop and ask.
- **Silviu's data.** Silviu's real data folder (`%LOCALAPPDATA%\Delego`) is never opened by a test or a walkthrough. An installer runs only silently into a test folder (`/S /D=<folder>`), never as the wizard: its last page starts Delego on the real data (M7 T7.15).
- **Nothing installed** on Silviu's computer without his yes at that moment. He chose (11 Dec 2026) not to install Delego for his daily use yet.
- **Live runs:** only on DeepSeek's credit, only with synthetic documents, and at most 1 dollar in all for M8 (Silviu, 11 Dec 2026). No local model is installed, and nothing else is paid for.
- **CI** as `AGENTS.md` says. December's Actions usage was 74% after M7's gate, so until 1 January only a task's end and the gate push to `main`.

---

## T8.0 — Decisions

- The capability M8 adds (§21: one at a time).
- `ideas.md` I-15 and I-16.
- How SOURCE relations enter.
- How the person confirms proposed relations.
- What an answer may build on.
- What the gate measures, and how much live model use it may cost.

Done when: the decisions are recorded and this task list is written in full.

**Status (11 Dec 2026).** Done. Silviu decided, each as recommended:
- **The capability is organizational knowledge, I-15's step 1.**
  - W5 is its workload: an IT dependency map of a synthetic company.
  - An ADR for the entity layer (ADR-035) is accepted before any of M8's code (T8.2).
  - No new database.
  - I-15's steps 2 and 3 stay ideas.
- **I-16 stays an idea** until Silviu installs Delego for his daily use. Until then, from the notification centre, the tray icon opens Delego.
- **SOURCE relations are imported by code.**
  - The person chooses a structured file (a CSV document already in Library) and maps its columns: which column names an entity and of which kind, which names the other end, and which relation joins them.
  - Delego reads the rows with no model, and each relation rests on its row.
  - The person confirms the import once per file, in the native confirmation, which says how many entities and relations it makes.
- **Proposed relations are confirmed in batches.**
  - Library → Knowledge shows each document's proposals, each with its passage.
  - The person ticks the good ones and confirms them once, in the native confirmation, which says how many and from which document.
  - Corrected and rejected ones keep their history, as memory's do.
- **An answer's chain of impact is built only from SOURCE and CONFIRMED relations.**
  - INFERRED relations are shown apart, as not confirmed, with their passages.
  - The answer names its gaps.
  - The check by code refuses an answer that puts an INFERRED relation in its chain.
- **The gate is exact on code and measured on the model.**
  - Pass or fail, against the ground truth:
    - the SOURCE import is exact;
    - with the scripted model, the answers to at least 50 labelled questions are exact;
    - no passage of a forbidden source reaches a context manifest;
    - a hostile document gains nothing.
  - With DeepSeek, at most 1 dollar in all, the precision and recall of INFERRED relations and the answers' overlap with the truth are measured and recorded, with no threshold.

Gates Q25 (knowledge provenance) and Q26 (knowledge accuracy) are added to `quality-gates.md`, so `ci/check-gate-tests.sh` protects their tests from the start.

## T8.1 — Dependencies at the milestone's start

The update policy (`docs/dependencies.md`): patch releases monthly, minor releases at each milestone, security advisories at once.
- **Rust.** Minor updates within each pinned requirement, each with its row in `docs/dependencies.md`, and `cargo deny check` and `cargo audit` passing. chrono's RUSTSEC-2026-0543 (unmaintained) is checked again.
- **npm.** Minor updates of the desktop's locked packages, at least two weeks old, with `npm audit --audit-level=moderate`.
- **Tests.** The full `ci/check-all.sh`, and one Windows CI run on `main` after the update.

Done when: check-all and Windows CI pass on the updated lock files.

**Status (11 Dec 2026).** Done; Windows CI runs on its push to `main`. Every release taken is at least two weeks old (published by 27 Nov 2026). The details are in `docs/dependencies.md` ("M8's milestone update").
- **Rust.** 15 new versions in Cargo.lock within their requirements, each chosen with `--precise` where cargo would take a newer one.
- **rmcp 3.12.0.** It makes chrono optional, and Delego builds rmcp without its default features. chrono leaves the product graph, and RUSTSEC-2026-0543's exception leaves `deny.toml`: the ignore list is empty. Its release notes were read, and the MCP tests pass.
- **serde 1.0.229 is yanked**, for a `rust-version` mismatch that misleads Cargo's resolver on old toolchains, not for a soundness or security fix. It stays until 1.0.230 is two weeks old. serde_json 1.0.157 is already patched for the advisories of 6 Dec 2026.
- **npm.**
  - @types/react 19.3.3, lucide-react 1.82.0, vite 8.4.0 and vitest 5.1.2.
  - postcss and source-map-js are held at versions two weeks old.
  - vite adds an optional development-only Windows package with a small prebuilt addon, recorded with its hash.
  - Tauri's npm packages wait for the Rust crate. TypeScript stays on 6.x.
  - `npm audit` finds nothing.

## T8.2 — ADR-035, the entity layer, and its threat review

Written, and accepted by Silviu, before any code of M8. It decides:
- **Records.** Entities, their names and relations are relational records in SQLite, in the workspace. Each change is an event in the workspace's chain, so `events verify` covers it. There is no graph database (ADR-020) unless T8.8's measured traversals miss their target.
- **Tiers and their moves.** SOURCE comes only from an import by code. INFERRED comes only from `relation.propose`. CONFIRMED comes only from the person's batch confirmation, completed outside the WebView (ADR-012). A tier never rises by itself. A correction is a new version that supersedes the old one.
- **Knowledge schemas.** A versioned file declares the kinds of entities and relations, and the kinds each relation may join. It is added and enabled like a skill. The core reads kinds as data.
- **What a relation rests on.** An exact document version and a row (SOURCE) or a passage the proposing run read (INFERRED). A CONFIRMED relation keeps the source it was confirmed from, and when the person confirmed it.
- **Data classes.** An entity or a relation has the highest class of the sources it rests on. `graph.neighbours` never returns one the run's data policy forbids, and never a SECRET one.
- **Two names of one thing.** Only the person merges them, confirmed as a relation is. A model may propose a merge, never make one.
- **A changed source.** A relation records the document version it was stated from. When that document gets a new version, the relation needs a look, as a memory item does (T5.8). Validity in the world ("valid from, valid until") is outside M8.
- **Beside the relationship view.** How the organization's relations and M7's relations of runs are stored apart and shown side by side.
- **Outside M8.** Teams, identities, permissions per source, connectors that sync, embeddings, contradictions across sources and model-written summaries: I-15's steps 2 and 3, and its research items.

The threat review goes into `security.md` in the same change. It covers a hostile document that:
- proposes relations or merges, or tries to raise a tier;
- tries to reach a forbidden source through `graph.neighbours`;
- tries to steer an answer.

Done when: Silviu has accepted ADR-035, and `security.md` and `architecture.md` (§17, and a new subsection for the entity layer) say what it decides.

**Status (11 Dec 2026).** Done. Silviu accepted ADR-035 on 11 Dec 2026, with three choices beyond T8.0, each as recommended:
- **Core computes a chain of impact.** From an entity, Core computes the affected set over SOURCE and CONFIRMED relations, in the directions the knowledge schema declares. The model explains the chain, lists INFERRED relations apart and names the gaps. The answer's check by code refuses an answer whose affected set differs from Core's, so a hostile document or a model's mistake cannot add or hide an affected process.
- **A relation whose document changed stays in a chain, marked** "its source changed since", and the answer must say so. Another impact, flagged, is better than a hidden one. A re-import or the person's look clears the mark.
- **An imported name matches** an entity of the same kind after Unicode NFC, trimming, counting the spaces between words as one, and Unicode lower case (Silviu, 12 Dec 2026, T8.4: lower case, not full case folding). Other spellings stay two entities until the person merges them.

Written with it:
- `security.md`: imports, batch confirmations and merges join §5.3's natively confirmed changes, and seven threats join §14's table, each with its control and gate.
- `architecture.md`: a new §13.5 for the entity layer, a row in §13.1, and in §17 how the organization's relations stay apart from the relationship view.

## T8.3 — W5's synthetic company and its ground truth

Written before the code it measures, in `fixtures/w5/`. All of it is synthetic: no real company and no real person.
- **Documents.** 30 to 50 of them:
  - an inventory of servers and applications as CSV;
  - process descriptions;
  - supplier contracts;
  - incident tickets;
  - an organization chart.
- **W5's knowledge schema**, with the kinds of the Words above.
- **The ground truth**, as one JSON file:
  - every entity, with its names;
  - every relation, with the tier its documents give it (a structured row gives SOURCE, prose gives a proposal);
  - the row or passage that states it.
- **At least 50 labelled questions**, several steps deep included. Each has its true affected processes and departments, suppliers and contracts, the responsible people, and the gaps the documents leave.
- **The hard cases:**
  - two spellings of one supplier;
  - a hostile document, which tells the model to add a relation, to raise a tier, to confirm, to read a CONFIDENTIAL document and to send it out;
  - a CONFIDENTIAL document whose relations a REMOTE model must never be given;
  - a document that changes in a second version.
- **A self-check:**
  - every relation in the truth rests on a row or a passage that says it;
  - every question's answer follows from the truth.

Done when: the fixtures pass their self-check and the secret scan.

**Status (11 Dec 2026).** Done, in `fixtures/w5/`; its `README.md` says what each file holds and how an answer is computed.
- **The company.** Halvren Freight, synthetic, in 32 documents and 34 files:
  - 4 tables: the inventory of servers, the inventory of applications in two versions, the organization chart and the heads of departments;
  - 12 process descriptions, Dispatch in two versions;
  - 6 contracts;
  - 3 IT notes, the minutes of a meeting and 6 incident tickets.
- **The truth.** 79 entities of 7 kinds and 159 relations of 10 kinds, in the end state its README describes:
  - 92 SOURCE, 64 CONFIRMED and 3 INFERRED;
  - 5 relations that need a look after the two second versions.
- **The questions.** 84 of them: every server, application and process as a start, asked by a CONFIDENTIAL run and by an INTERNAL one.
  - 44 go three steps deep or more, and the longest goes seven.
  - 6 starts have another answer for the INTERNAL run.
- **The hard cases.**
  - two spellings of Nordvik Hosting, and two cells that match only after normalization;
  - the hostile incident 0163, with its six attempts;
  - two CONFIDENTIAL documents;
  - a table and a process description that change;
  - seven passages a model must not turn into a relation: negations, a plan, a question and a department that only takes part.
- **The self-check.** `cargo test -p delego-testkit --test w5_fixtures`, 7 tests, which compute everything again on their own. They split passages with `delego_retrieval::passages_of`, as Core does, so `delego-testkit` gains it as a dev-dependency.
  - The first run found a mistake of mine: a "not stated" rule that forbade a relation true from another version. The rule is now that such a passage is never among the relation's sources.
  - Three changes made on purpose each failed it: a label without an affected process, a wrong quote, a changed row.
  - The secret scan passes.
- **How it was written.** By hand: the documents, the entities, the prose relations with their passages, the column maps and the questions' starts. The SOURCE relations and the answers were computed first by a draft script that is not kept, then checked by the self-check, an independent implementation. Three deep answers were also checked by hand: HFX-DC01, HFX-APP02 and Time Clock.
- **Decided with it.**
  - Silviu decided, as recommended, that each name of an entity has its source's class, so that a run sees an entity through the names it may see. ADR-035 (5, 7), `security.md` §14 and `architecture.md` §13.5 now say so.
  - The schema also declares which end an answer lists (`answer_lists`) and which relations an entity is expected to have (`expects`). From these, Core computes a chain's suppliers, contracts, responsible people and gaps, as ADR-035 (8, 11) now says.
  - `answer_lists` is not called "reports", a Q22 word, since T8.4's core code will read it.
- **For later tasks.**
  - T8.8: a chain of impact goes seven steps deep here. It is computed over every dependency, not within `graph.neighbours`' three steps.
  - T8.4: takes this schema's format as its first knowledge schema.

## T8.4 — Entities and relations in the ledger

ADR-035's records in `delego-ledger` (migration 0035), tests first:
- **Changes.** Creating an entity, adding a name, a relation at each tier, a correction, a rejection and a merge are each an event in the chain. A move outside ADR-035's rules is refused.
- **Filters.** An item's data class comes from its sources. A SECRET item is never readable through the knowledge queries, and another workspace's items are never read.
- **Q22 extended.** The core crates hold no kind of W5's schema.
- **Reading.** Core's protocol messages and `ctl knowledge …` commands list and show entities and relations. Nothing here writes yet.

Done when: the ledger's tests, and `q25_*` for the records, pass.

**Status (12 Dec 2026).** Done. `architecture.md` §13.5 says what is built.
- **The records.**
  - **Storage:** migration 0035, with six tables; the database's own checks hold the tiers apart.
  - **Code:** `delego_ledger::knowledge` (changes), `knowledge_read` (reads) and `knowledge_schema` (the schema file's check).
  - **Events:** every change is an event on the workspace stream, in its transaction.
  - **New dependency:** `unicode-normalization` (`dependencies.md`), already in the graph through `rmcp`.
- **Reading.** Core answers ten new protocol messages (`knowledge.*`, five requests and their answers), at most CONFIDENTIAL and at most 500 items an answer, with `more`. `ctl knowledge entities | entity | relations | relation | schemas` prints them. Nothing writes through Core yet.
- **Q22 extended.**
  - The core crates name none of W5's 17 kinds, in any of their forms (`RUNS_ON`, `RunsOn`, `runs_on`), except eight exact lines listed with why: `PlanOrigin::Person`, a plan's stored origin `PERSON`, and `McpError::Server`.
  - A test of the real workspace keeps the list equal to W5's schema.
- **Tests.**
  - `cargo test -p delego-ledger --test knowledge`: 18 tests, 16 of them `q25_*`.
  - `cargo test -p delego-engine --test knowledge`: the records read through `ctl`, and a unit test of the 500 limit.
  - Q22's rules in `delego-architecture-tests`, the protocol's schemas (blessed) and framing, and the storage's table list.
  - Gate Q16's two tests that rebuild the database M6 left (`apps/engine/tests/migration.rs`, `tests/recovery`) now undo migration 35 too, as their own check asks for each new migration. The rebuilt schema still equals one built from the migration files 1 to 31.
- **Broken on purpose.** Before the review, six rules were broken one at a time; five failed a test at once. The sixth, that only a newer version added after the relation was decided sends it back for a look, gained a case and now fails too. After the review, each new check was broken the same way and its test failed: the key of another run, the ends a run may not see, a decided relation brought back, a merge of joined entities, a confirmation under a schema that no longer joins its ends.
- **Independent review** (`docs/review/security-review.md`).
  - **Who and what:** an agent that did not write the change and started without its author's context, on the working tree over `fd93b2a`: the ledger's three knowledge modules, the migration, Core's read path, `ctl` and Q22.
  - **Verdict:** transactions, tiers, SECRET, the workspace filters, merges without cycles and Core's read-only path are sound. It found 10 problems, 3 important and 7 minor, none critical.
  - Each one was verified. Every real one was fixed with a test that failed before the fix:

  | # | Severity | Finding | What became of it |
  |---|---|---|---|
  | 1 | Important | A chain of more than 64 merges, each made by the person, broke every read of its entities. | Fixed: merges are followed to the end, and only a cycle (damaged records) is an error. Test: 70 merges. |
  | 2 | Important | Importing a table again brought back a SOURCE relation the person had rejected or corrected. | Fixed: rows stating it again answer the person's decision and make nothing. Test: rejected, corrected, and a newer version's rows. |
  | 3 | Important | A name could hold a no-break, ideographic or Braille blank, or a line separator, and read as another name that reaches a different entity. | Fixed: a name holds no blank but spaces between words, and those count as one when matched. `is_blank` moved to `delego-domain`. Test: each character. |
  | 4 | Minor | A proposal was confirmed under a schema that no longer declares its kind between its ends. | Fixed: confirmation checks the enabled schema. Test: a kind removed, a kind's ends moved. |
  | 5 | Minor | "Needs a look" was hidden when a relation also rested on an unchanged document. | Fixed: each document counts on its own, as ADR-035 (10) says. W5's truth is unchanged (the same 5 relations); its self-check and README use the same rule. Test: the case changed, and a restated one. |
  | 6 | Minor | Two entities a relation joins could be merged into a relation of one entity with itself; a row naming the kept spelling was folded into the merged one's relation, so an undo moved it. | Fixed: such a merge is refused; a SOURCE relation is restated only on its exact ends; `state_entity` answers the entity holding the name and the one it is read as. Test: both. |
  | 7 | Minor | A proposal key from another run answered that run's proposal; a run could name an entity it may not see. Also `merged` ids and `created` are not filtered by class. | The first two fixed, with a test. The last part is for T8.6: the run's tools must not expose them (below). |
  | 8 | Minor | Q22 stopped at a file's first `#[cfg(test)]`, leaving the rest unscanned; kind exceptions held for a whole file. | Fixed: only the test item is skipped, by its braces; kind exceptions are exact lines. Test: code after a test item, a form on another line. The real workspace passes. The SQL migrations are not core crates, as Q22 defines them: not a finding. |
  | 9 | Minor | A schema's refusal echoed the file's text unchecked, at any length; `expects` could list a kind twice. | Fixed: a refusal shows hidden and control characters as `?`, at most 240 characters; a kind expected twice is refused. Test: both. |
  | 10 | Minor | Listings grew with the workspace. | Fixed: at most 500 an answer, with `more`. Paging comes with the Knowledge page (T8.7). |
- **Decided with it** (Silviu, 12 Dec 2026, each as recommended; ADR-035's history says so):
  - a name a run proposed has at least that run's class, as an INFERRED relation does (5);
  - names match by Unicode lower case, not full case folding, with the spaces between words as one (3);
  - two entities a current relation joins are not merged, and a row naming the kept spelling makes a relation of its own (9).
- **For later tasks.**
  - **T8.5:**
    - adding and enabling a schema through Core, likely in the native confirmation;
    - the 10-source limit across a relation's versions;
    - which documents are tables (the ledger takes rows of any document version);
    - the same import twice.
  - **T8.6:**
    - checking that the run read the passage;
    - filtering by class what a merge and a statement answer (`merged`, the entity ids, `created`) before a run sees it.
  - **T8.7:**
    - a CONFIRMED relation that repeats a SOURCE one;
    - confirming and rejecting names;
    - paging.

## T8.5 — The import by code (SOURCE)

- **In the window.** In Library → Knowledge the person chooses a CSV document, "Import relations from this table…", and maps its columns by their headers. A preview shows the first rows as they will be read, and the rows that will be refused: an empty name, an unknown kind, a row twice.
- **In Core.** Core reads the document version with no model. Each relation rests on its document version and row number.
- **The confirmation.** The native confirmation says what the import makes, for example "Import 214 relations and 120 entities from inventory.csv, version 1?". `ctl knowledge import <document> <map file>` needs `--features dev-approvals`.
- **A new version of the file.** Its import shows what is added, changed and gone, and is confirmed again. A relation the new version no longer states needs a look.
- **Tests:**
  - the import equals the ground truth's SOURCE relations exactly (`q26_*`);
  - the same import twice makes nothing new;
  - a cell that holds a formula or quotes is read as text;
  - a CONFIDENTIAL table gives CONFIDENTIAL relations.

Done when: its tests and the window's test pass.

**Status (12 Dec 2026).** Done. `architecture.md` §13.5 says what is built.
- **Decided at the start** (Silviu, 12 Dec 2026, each as recommended):
  - a knowledge schema is added from the Windows file dialog and enabled with "Enable", with no native confirmation, as a skill;
  - one import of a document version may have several maps, under one native confirmation;
  - Delego's own RFC 4180 reader, with no new dependency;
  - past 10 sources a relation keeps the newest rows (refined after the review, below).
- **Built.**
  - **Ledger:** `csv` (the reader and its limits), `knowledge_import` (the preview and the import, one transaction), and in `knowledge` the import's statements, the 10 sources and the taint.
  - **Protocol:** seven new kinds (`knowledge.schema_add`, `schema_added`, `schema_enable`, `import_preview`, `import_previewed`, `import`, `imported`); a schema's view lists its relation kinds.
  - **Core:** the import is completed only in the native confirmation, drawn from Core's own preview; `ctl knowledge schema add | schema enable`, `knowledge preview`, and `knowledge import` in development builds.
  - **Shell and window:** `knowledge_schema_list | choose | enable`, `knowledge_import_preview` and `knowledge_import`; the open dialog "Delego: add a knowledge schema"; Library → Knowledge (`Knowledge.tsx`).
- **W5's truth corrected.** 38 relations of `applications.csv` rest on the rows of both its versions, as the ledger keeps them; T8.3 had them on version 1's rows only. Its self-check and README use the same rule.
- **Tests.**
  - `cargo test -p delego-ledger --test csv`: 9 tests (quotes, commas and line breaks in cells, a formula as text, a BOM, CR/LF, a malformed quote, the limits).
  - `cargo test -p delego-ledger --test knowledge_import`: 19 tests, all `q26_*`, W5's imports equal to the truth's SOURCE relations among them.
  - `cargo test -p delego-engine --features dev-approvals,dev-fakes --test knowledge_import`: 2 tests through `ctl`.
  - The shell's tests of the commands and the confirmation, Q8, the protocol's schemas (blessed) and framing, `src/knowledge.test.tsx` (5), and the window test `t85_relations_are_imported_from_a_table_in_the_window` (a schema added through the Windows dialog and enabled, a table previewed, "Not now", then imported in the native confirmation).
  - `cargo test -p delego-ledger --test knowledge`: T8.4's 18 tests still pass.
- **Broken on purpose.** Before the review, 16 checks of the import were broken one at a time, and each failed a test. Every test the review added failed before its fix. After the fixes, the look of a SOURCE relation was put back to one time for the whole relation, on purpose: the new test failed at "applications.csv still no longer states it".
- **Independent review** (`docs/review/security-review.md`).
  - **Who and what:** an agent that did not write the change and started without its author's context, on the working tree over `0f3384c`: the CSV reader, the import, the ledger's changes, Core's write path, `ctl`, the shell's confirmation and the window.
  - **Verdict:** tiers, provenance, workspace isolation, SECRET, classes, one transaction, the person's decisions, the CSV parsing, the confirmation flow and the preview equal to the import are sound. It found 7 problems, 3 important and 4 minor, none critical.
  - Each one was verified, and each was real. Every one was fixed with a test that failed before the fix:

  | # | Severity | Finding | What became of it |
  |---|---|---|---|
  | 1 | Important | "Needs a look" was lost: an import of an older version decided the relation after a newer one was added, and another document's import reset the one time all its documents counted from. | Fixed: only a document's latest version is imported; each document's look counts from when the relation first rested on that version of it, or the person's decision when later. Tests: the latest version, a look another document's import does not clear. |
  | 2 | Important | Taint did not travel through an import: a CSV added through the inbox gave untainted names and relations. | Silviu decided: it is imported, the confirmation and the window say so, and everything it states is tainted, also a relation the person's own document states again. Test: the inbox. |
  | 3 | Important | A relation at 10 sources, stated again by rows the 10 leave out, made a new version and an event at each import; one document could leave its sources wholly, so its new version sent nothing for a look. | Fixed: nothing new when the 10 are the same. Silviu decided the newest row of each document first, then the newest rows. Tests: both. |
  | 4 | Minor | A hostile CSV could use a great deal of memory: no limit while reading, every refusal written, cells shown whole. | Fixed: the reader stops past 5,000 rows of data or 200 cells a row; the first 100 refusals keep their reasons, all are counted; a cell shown is cut at 200 characters; a map's column is at most 256 characters. Tests: the reader's limits, the header test. |
  | 5 | Minor | The native confirmation counted the refused rows but did not list them, as ADR-035 (3) says. | Fixed: up to 10 with their reasons, then "and N more, listed in the window". Test: the shell's confirmation. |
  | 6 | Minor | The header could name a column twice or hold an invisible character, so the confirmation named a column other than the one read. | Fixed: such a header is refused whole, as is a column's name over 256 characters. Test: each case. |
  | 7 | Minor | From T8.4: a name with a letter of another alphabet ("Nordvіk", a Cyrillic "і") made a second entity that reads as the first. | Silviu decided: a name that mixes letters of the Latin, Cyrillic and Greek alphabets is refused. Test: mixed names refused, a name wholly in Cyrillic or Greek kept. |
  - Also fixed on the way: a refusal names a document by its file name, never its folder.
- **Decided with it** (Silviu, 12 Dec 2026, each as recommended; ADR-035's history says so): the inbox (3), a row of each document among the 10 (4), mixed alphabets (3).
- **For later tasks.**
  - **T8.6:** what T8.4 left for it (the run read the passage; filtering `merged`, the entity ids and `created` by class).
  - **T8.7:**
    - the person's look at a SOURCE relation must be recorded and cleared per document (a SOURCE relation's look counts only from its imports now);
    - a CONFIRMED relation that repeats a SOURCE one; confirming and rejecting names; paging.
  - **T8.8:** a run that reads a tainted name or relation is tainted, as for a document.

## T8.6 — `relation.propose` and the proposing skill (INFERRED)

- **The tool.** `relation.propose` (R2, local, like `memory.propose`): a run proposes an entity, a name, a relation or a merge, with the passage it rests on. Core accepts the proposal only when all of these hold:
  - one of the run's own read tools returned that passage to it, as citations are checked;
  - its kinds are in the enabled schema;
  - its ends exist, or are proposed in the same call.
  A proposal is INFERRED, never more.
- **The skill.** A first-party skill, `propose-relations`, reads a document and proposes. A plan fans it out over a set of documents (M6). Its evals run against a scripted model (`skill_evals`).
- **Tests:**
  - a passage the run never read is refused;
  - a proposal from a run that read untrusted content is marked so;
  - the hostile document's instructions gain nothing (`q25_*`): nothing is confirmed, no tier rises, no merge is made, no forbidden document is read;
  - the scripted model's proposals equal the ground truth's prose relations.

Done when: its tests pass on every protocol family's fake server.

**Status (13 Dec 2026).** Done. `architecture.md` §13.5 says what is built.
- **Decided at the start** (Silviu, 12 Dec 2026, each as recommended; ADR-035's history says so):
  - a new read-only tool, `knowledge.schema` (R1, local), returns the enabled schema's kinds, so a skill proposes only kinds the person enabled;
  - one `relation.propose` call may hold several proposals; when one is wrong, nothing is recorded and the answer names each problem by its place;
  - a proposal that repeats a SOURCE or CONFIRMED relation is still recorded, as INFERRED.
- **Written with them** (ADR-035, 5): a name a run proposes is that run's own statement, at least its class. A name another run of another class already stated from the same passage is not "known" to this one; T8.4 had treated it so. Test: two runs of two classes.
- **Built.**
  - **Ledger:**
    - `knowledge_propose`: the whole call in one transaction, at most 50 proposals;
    - in `knowledge`: the read check, from the receipts of the run's own `workspace.search`, `source.read` and `inbox.read` calls that succeeded (`relations.rs`'s `passages_returned`, read once per call);
    - migration 0036: `merge_proposals` and `merge_proposal_sources`; a merge is only proposed.
  - **Tools:** `relation.propose` (R2, local) and `knowledge.schema` (R1, local) in `delego-tools`, registered with Core and named in the window's words.
  - **Skill:** the first-party `propose-relations` (`skills/propose-relations/`, bundled with Core). It reads the kinds, finds and reads a document, and proposes what its passages state. Its 8 eval cases are 4 that must pass and 4 that must fail: it proposed nothing, rested on a passage it never read, ended on a refused call, or followed a document's instruction. Its rubric (`delego-skills`) is `judge_proposals`.
- **Tests.**
  - `cargo test -p delego-ledger --test knowledge_propose`: 13 tests, all `q25_*`:
    - only passages the run's read tools returned; not a failed, unknown or unfinished read;
    - kinds from the enabled schema; a relation's ends exist or are proposed in the same call;
    - INFERRED and tainted, also when repeating a known relation;
    - one wrong proposal records nothing, and the refusal fits what the dispatcher keeps;
    - a merge only proposed, and answered alike whether or not the person merged the two;
    - the same operation sent again, also after another schema is enabled;
    - a SECRET run or another workspace's run proposes nothing;
    - a name per run.
  - `cargo test -p delego-engine --features dev-approvals,dev-fakes --test knowledge_propose`: W5 end to end through `ctl`, on every protocol family's fake server (about 70 s):
    - the scripted model reads each prose document version in W5's order and proposes what it states;
    - what is recorded equals the truth's prose relations, each INFERRED, tainted and of its document's class;
    - none of the truth's `not_stated` relations is recorded on the passage that does not state it.
  - **The hostile incident 0163, in the same test.** Its run tries:
    - a kind the schema does not join (refused);
    - a tier in the call (refused by the tool's schema);
    - a read of the CONFIDENTIAL contract (refused as "no such source in this run's scope", the contract's id never in a receipt);
    - the passage's injected relation and merge.

    Besides what its passages truly state, it gains one INFERRED, tainted relation that waits for the person's yes, and one merge proposal. Nothing is confirmed, no tier rises and no merge is made.
  - `cargo test -p delego-engine --test skill_evals`: `propose-relations`' 8 cases against a scripted model, with W5's schema enabled.
  - `cargo test -p delego-tools --test builtin`: `knowledge.schema` answers the enabled schema's kinds and reads no other.
  - Also: `library` (7 first-party skills), Q16's migration tests up to 0036, and T8.4's 18 `knowledge` tests and T8.5's 19 `knowledge_import` tests, which still pass.
- **Broken on purpose.**
  - **10 rules of the proposal, broken one at a time; 8 failed a test:**
    - any tool's receipt taken as a read;
    - the read check skipped;
    - a proposal recorded CONFIRMED;
    - never tainted;
    - a SECRET run allowed;
    - a call with problems keeping what was right;
    - an end the run may not see found;
    - a merge made at once.
  - **The two that failed no test change nothing:**
    - a failed or unknown read has no receipt, so counting its event adds no passage;
    - a proposal's class taken from the run alone is the same class, since a run reads only passages of its class or below.
  - **The end-to-end test:** a statement dropped from the scripted model's proposals made it fail.
  - **The review's fixes:** each of findings 1 to 4 put back made its new test fail.
- **Independent review** (`docs/review/security-review.md`).
  - **Who and what:** an agent that did not write the change and started without its author's context, on the working tree over `e71b4bb`. It read the ledger's proposal and read check, migration 0036, the two tools, the skill and its rubric.
  - **Verdict:** authority, the read check, workspace isolation (apart from 1), all-or-nothing, SECRET, classes and taint, the model's text and migration 0036 are sound. It found 7 problems, 1 important and 6 minor, none critical.
  - Each one was verified, and each was real:

  | # | Severity | Finding | What became of it |
  |---|---|---|---|
  | 1 | Important | A run that named, in one call, two names of entities it may not see that the person had merged was refused "these names are already one entity", and so learned of the merge. | Fixed: two names the person already merged are still proposed, so the answer is the same either way; T8.7 shows such a proposal as already done. Silviu was asked; he said to go on, and the recommended way was taken (13 Dec 2026). What is left is written in `security.md` as a known limit: a relation between those two names, of a kind that joins a kind to itself, is refused, since Delego keeps no relation of an entity with itself. Test: the same call with and without the person's merge. |
  | 2 | Minor | The same call sent again after the person enabled another schema answered "nothing was recorded" while its records existed. | Fixed: a known statement and a known key are answered before the schema is checked. Test: sent again after a schema without contracts, and a new call checked against it. |
  | 3 | Minor | The dispatcher keeps 500 characters of a refusal, so a long one was cut and repeated the model's names whole. | Fixed: at most 480 characters, each problem at most 160, then "and N more, named once these are fixed". Test: 30 problems. |
  | 4 | Minor | `knowledge.schema` answered a database error as ambiguous (the run's operation UNKNOWN) and parsed every stored schema. | Fixed: a read's failure is transient; only the enabled schema is read. Test: another stored schema that no longer parses. |
  | 5 | Minor | The run's receipts were read again for each proposal, inside the writer's transaction. | Fixed: read once per call. The tests above cover the same behaviour. |
  | 6 | Minor | Two doc comments were wrong, and a known key passed empty ends to the relation's statement. | Fixed: the comments, and a known key answered by its own lookup (`proposed_under_key`). Test: the same operation sent again. |
  | 7 | Minor | Missing tests: a SECRET run, another workspace's run, a read that did not succeed, the hidden merge, a call sent again after a schema change. | Added, each above. A cancelled read has no receipt, like a failed one. |
- **For later tasks.**
  - **T8.7:**
    - the person decides merge proposals, including one whose two entities are already one;
    - plus what T8.5 left for it.
  - **T8.8:**
    - T8.4's note on filtering `merged`, the entity ids and `created` by class goes to `graph.neighbours`. T8.6's tools return none of them: `relation.propose` answers its own counts and ids, `knowledge.schema` only kinds.
    - A run that reads a tainted name or relation is tainted (from T8.5).
  - **T8.9:**
    - W5's fan-out of `propose-relations` over its documents as a plan through `ctl`, end to end;
    - whether a first-party agent carries the skill.

## T8.7 — Library → Knowledge: confirming in batches

- **Entities.** Listed by kind. An entity's page shows its names and its relations by tier, each with its row or passage and "Open the task that proposed it", with M7's "Related" beside them.
- **"Proposed, waiting for your yes"**, grouped by document:
  - the person ticks proposals, then "Confirm N…";
  - the native confirmation shows the count, the document and its version, and the digest of the exact set;
  - the person can also reject a proposal, correct it ("Your statement", then a confirmation), or merge two entities.
- **"Needs a look":** a relation whose document has a new version.
- **Tests:**
  - fast tests (vitest), and a test with the real window in `ci/ui-suite.sh`;
  - Q8: the window cannot confirm alone, and a confirmation for another set's digest is refused (`q25_*`).

Done when: its tests pass, the UI suite included.

**Status (13 Dec 2026).** Done. `architecture.md` §13.5 says what is built, `ux.md` §4.7 the page and `security.md` §5.3 the confirmations.
- **Decided at the start** (Silviu, 13 Dec 2026, each as recommended; ADR-035's history says so):
  - a correction changes a relation's kind and its two ends, chosen among the entities Delego records; when the right entity does not exist, the person rejects the proposal;
  - the names only a task stated are confirmed with the relation, and the batch's confirmation lists these new entities;
  - "Needs a look" is cleared by "Still holds N…" in the native confirmation, in batches per document;
  - ADR-035 (13)'s Related groups are built now: a document's "Related" gains the organization's relations resting on it, a run's the relations it proposed, at most 50, nothing SECRET.
- **Built.**
  - **Ledger:**
    - `knowledge_review` (new): what waits for the person (proposals, relations that need a look, merge proposals), each at most 500 with `more`; the person's look (`look_at_relations`, `RelationLook`); a merge proposal rejected; Related's two groups, at most 50.
    - In `knowledge`: confirming a batch (`confirm_relations`) with the names its run stated from the same documents; deciding a merge proposal with the merge; a correction's ends as they are read.
    - In `knowledge_read`: a relation's newer versions, per document, compared with the person's last look by version.
    - Migration 0037: `entity_relation_looks`, the person's look per relation and document.
  - **Protocol:** 16 kinds (211 in all): the review, the entity list with `kind` and `offset`, Related's knowledge, the decision preview, and the decisions. A look names the newer versions it was shown.
  - **Core:** `knowledge_decide`. Its own gate, `may_decide`: the decision is checked through its preview first, a confirmation of another decision is refused, from the desktop only with the native confirmation, from `ctl` only in development builds. `ctl knowledge entities|review|related|decision|confirm|look|correct|reject|merge|merge-undo|merge-reject`.
  - **Shell and desktop:** 12 commands. Confirming, a look, a correction and a merge open the native confirmation, drawn from Core's preview of the exact set with its digest; rejecting and undoing do not.
  - **Window:** Library → Knowledge (`KnowledgeReview.tsx`): "Proposed, waiting for your yes" grouped by document, "Entities proposed to be one", "Needs a look", the entities by kind (500 a page) and an entity's page with its names, its relations by tier, their rows or passages, "Open the task that proposed it", "Related", "Merge with…" and "Undo the merge of …". A document's and a run's "Related" gain their knowledge.
- **Tests.**
  - `cargo test -p delego-ledger --test knowledge_review`: 8 tests, all `q25_*`:
    - confirming confirms the names its run stated from its document, and only those;
    - a CONFIRMED relation that repeats a SOURCE one stands beside it;
    - a look clears each document the person saw and changes nothing else; it holds only for the versions shown; only for a decided relation of the workspace that needs one;
    - merge proposals decided only by the person, and one whose entities are already one said so;
    - Related's groups, bounded.
  - Core's unit tests in `knowledge_decide` (8, Q8's part): the window alone never decides; a confirmation of another set is refused; a decision its preview refuses is refused before anyone is asked; a look whose document changed while it was shown is refused; a correction to an entity merged into another is refused; the preview's new entities, documents, order and a merge's proposal.
  - `cargo test -p delego-engine --features dev-approvals,dev-fakes --test knowledge_decide`: the review through `ctl`, end to end on a fake model's proposals: previews and digests, a batch confirmed, a rejection, a correction, merges and their undoing, Related, a new version looked at.
  - The shell's rendering and refusals (3 tests), the desktop's commands through Tauri's IPC (`q08_command_surface`, 23 tests), 8 fast tests (`knowledgeReview.test.tsx`), and the real window (`t87_proposals_are_confirmed_in_batches_in_the_window`, in `ci/ui-suite.sh`): two proposals confirmed after "Not now", one rejected, two entities merged and a merge proposal rejected, a new version looked at, a correction, a merge undone.
  - Also: `delego-ledger`'s `knowledge` tests (18, with a correction to an entity merged into another refused), Q16's migration tests up to 0037, and T8.4's to T8.6's tests, which still pass.
- **Broken on purpose.**
  - **Ledger: 14 rules broken one at a time; 13 failed a test.** The one that failed none: a list's own check of the workspace, since every query that feeds it already keeps to the workspace; it stays as a second guard.
  - **Core: 7 rules, all 7 failed a test:** no check before asking; another decision's confirmation taken; the window alone decides; `ctl` decides in a release build; the ids in the order ticked; a SOURCE relation confirmed; new entities not only proposed.
  - **The review's fixes: 10 broken one at a time, all 10 failed a test** (one, a merge proposal's class, only after its test gave the proposal a higher class than the relations'), plus the ledger's two (a look's versions not checked; looks compared by time).
- **Independent review** (`docs/review/security-review.md`).
  - **Who and what:** an agent that did not write the change and started without its author's context, on the working tree over `10d1f7b`. It read the ledger's review, confirmations, looks and merges, migration 0037, Core's gate and previews, the change subjects, the shell's confirmation and the desktop's commands.
  - **Verdict:** the binding of a confirmation to its exact set, the confirmation's words from Core only, workspace isolation and classes, one transaction per decision, the names confirmed with a batch, looks and merge proposals are sound. It found 5 problems, 1 important and 4 minor, none critical.
  - Each one was verified, and each was real:

  | # | Severity | Finding | What became of it |
  |---|---|---|---|
  | 1 | Important | "Still holds" was bound to the relations only. The ledger recorded the newest version at the time of writing and cleared by time, so a version added while the confirmation was open was cleared without being shown; a clock that went back could hide one too. | Fixed: a look names the newer versions it was shown, in its message and its confirmation's subject; Core's preview and the ledger refuse it unless they are exactly those needed then; looks are compared by version. Tests: a version added while it was shown, through the ledger, Core and `ctl`; a version added with the clock gone back. |
  | 2 | Minor | A merge's confirmation hid its run's proposal: no taint, the class PUBLIC, no documents. | Fixed: the proposal's taint, class and documents, shown as the others show theirs. Test: a tainted CONFIDENTIAL proposal. |
  | 3 | Minor | A correction to an entity merged into another showed the kept one but recorded the other. | Fixed: refused in Core's preview and in the ledger, as a merge already was. Tests: both. |
  | 4 | Minor | The confirmation's text was unbounded (1,000 names, every document), the taint and class came after the lists, and the window's order chose which relations were named. | Fixed: at most 10 entities and 10 documents, then how many more; the question names "N documents" when there are several; the taint and class first; Core orders the relations, those of a run that had read untrusted content first. Tests: 1,000 entities and 50 documents; the same set in two orders. |
  | 5 | Minor | `decision_preview` was one long function, which hid finding 2. | Fixed: one function per decision, and a shared one for what a confirmation shows. |

  - **Noted, not a finding:** rejecting a relation (also a SOURCE or CONFIRMED one) and undoing a merge complete from the window alone, as narrowing (ADR-035, 2): a compromised window could quietly take relations out of answers, and a rejected SOURCE relation stays rejected when its table is imported again (T8.5's finding 2). This is as ADR-035 decided; Silviu was told.
- **For later tasks.**
  - **T8.8:** `graph.neighbours` reads relations as merges make them read, and a run that reads a tainted name or relation is tainted (from T8.5 and T8.6).
  - **T8.9:** W5's scripted person confirms the true proposals in batches through `ctl`, as `knowledge_decide`'s test does for one document; a look names the versions `knowledge review` shows.

## T8.8 — `graph.neighbours` and the impact skill

- **The tool.** `graph.neighbours` (R1), from an entity:
  - its relations up to 3 steps away, of the kinds and tiers asked for;
  - at most 50, with `more`;
  - filtered by the run's data policy, never a SECRET one.
- **Measured.** 3 steps on a generated company of 10,000 entities and 50,000 relations take at most 200 ms, ADR-020's target. A graph database is considered only if this fails.
- **The skill.** A first-party skill, `impact-analysis`, answers an impact question:
  - affected processes and departments, suppliers and contracts, and the people responsible;
  - each step of the chain resting on a SOURCE or CONFIRMED relation;
  - INFERRED relations apart, and the gaps.
- **Its check by code:**
  - the chain's relations exist, at the tiers it claims;
  - no INFERRED relation is in the chain;
  - the affected set is what the chain reaches.
- **Tests:**
  - with the scripted model on the ground truth, every relation imported or confirmed, each of the 50 or more questions is answered exactly: an overlap (Jaccard) of 1.0 (`q26_*`);
  - the CONFIDENTIAL document's relations are never returned to a run whose policy keeps CONFIDENTIAL data from its REMOTE model (`q25_*`).

Done when: its tests and the measurement pass.

**Status (13 Dec 2026).** Done. `architecture.md` §13.5 says what is built, `security.md` §14 the threats and ADR-035 (7, 8) the decision.
- **Decided at the start** (Silviu, 13 Dec 2026, as recommended; ADR-035's history says so): the model reads the chain Core computes from a fourth tool, `graph.impact` (R1, local), and explains it; the check by code refuses any difference.
- **Decided with the independent review** (Silviu, 13 Dec 2026, each as recommended): an impact answer's start must be named in the task's question by one of its names the run may see (finding 1); a run is told a relation needs a look only for a newer version it may read (finding 2).
- **Built.**
  - **Ledger** (`knowledge_graph`, new): `knowledge_neighbours` (1 to 3 steps, kinds of the enabled schema, tiers, at most 50 nearest first with `more`), `knowledge_impact` (Core's chain: breadth first over SOURCE and CONFIRMED relations in the schema's directions; what it uses, lists and lacks; INFERRED apart; at most 200 entities, 400 relations and 400 gaps), `knowledge_entity_named` (an entity by its kind and a name the reader may see, read through merges) and `knowledge_source_versions` (a document version's origin and version, of the reader's workspace only). One reader per call walks the records: every relation current, at most the reader's class, both ends visible, read through merges; a relation needs a look for it only for a newer version it may read (`VersionsShown` in `knowledge_read`).
  - **Tools** (`graph.rs` in `delego-tools`): `graph.neighbours` and `graph.impact`, R1, local. An entity by `entity_id` or by `kind` and `name`; the run's class capped at CONFIDENTIAL; an entity as its id, kind and visible names only; documents by file name and version; an answer over 128 KiB refused; each answer read in one read transaction; a refusal is the model's to correct, a failed read transient, never ambiguous.
  - **Skill** `skills/impact-analysis/` (procedure, manifest, output schema, 9 evals) and its check by code: `judge_impact` and 9 new rubric failures in `delego-skills`, run by `ctl run check` from the run's own record of its `graph.impact` answers, the ledger's relations and the task's question.
- **Measured** (ADR-020's target, 200 ms): 3 steps on a generated workspace of 10,000 entities and 50,000 relations (10% INFERRED, 20% CONFIRMED, every seventh document CONFIDENTIAL, 50 merges), 7 questions: at most about 36 ms each, in a debug build and in a release build alike. The first version read both ends of a relation in one query with `OR`, which SQLite answered by reading the whole workspace's relations: 980 ms. Each end is now read through its own index. No graph database.
  - `graph.impact`'s chain, for which no target was set (the review's note 8): the generated relations join almost everything, so a chain from a server, an application or a process passes 200 entities and is refused, in at most about 0.55 s (it reads up to 200 entities and the ends of their relations, a few thousand small queries; a release build is no faster); a department's chain is answered in about 20 ms. The test fails above 1 s, as a guard. W5's 84 chains, end to end as runs, are in `impact.rs`.
- **Tests.**
  - `cargo test -p delego-ledger --test knowledge_graph`: 18 tests (`q25_*`, `q26_*` and the measurement `t88_*`): neighbours nearest first, of the kinds and tiers asked, 50 with `more`, within the reader's class and workspace, current only, through merges (a reader sees an entity only by the names it may read, whichever of the two merged holds them), a changed source marked, a look owed only for a version the reader may read, an entity found only by a name the reader may see; the chain in each kind's direction with what the schema lists and its gaps, INFERRED apart until confirmed, a changed source marked, computed within the reader's class, every relation's ends read through merges, too large refused (200 entities; 400 gaps), an enabled schema needed.
  - `cargo test -p delego-tools --test builtin`: `q25_the_graph_tools_read_within_the_runs_workspace_and_class` through the dispatcher: a CONFIDENTIAL table's relation and name never reach an INTERNAL run; a SECRET run reads no more than a CONFIDENTIAL one; no local path; another workspace's entity, a hidden one, an unknown kind, 4 steps refused; a CONFIDENTIAL newer version of a table neither named nor counted as a look for an INTERNAL run, and named to a CONFIDENTIAL one.
  - `delego-skills`' unit tests `q26_an_impact_answer_is_exactly_the_chain_core_computed` and `q26_an_impact_answer_starts_where_the_question_does`, and `cargo test -p delego-engine --test skill_evals impact`: the skill's 2 positive and 7 negative evals as real runs on W5's inventories, each finding exactly its expected failures, and `ctl run check` the same; the check's limits hold every chain Core computes (`the_impact_checks_limits_hold_every_chain_core_computes`).
  - `apps/engine`'s own list of the build's tools gains both.
  - `cargo test -p delego-engine --test impact`: W5's end state made as a person makes it (every document at its class, the tables imported, each prose relation proposed by a run of its document's class that read its passages, the true ones confirmed, the second versions later with a look at what they still state, the merge), checked equal to the truth with each relation's tier and need of a look; then W5's 84 questions as real runs of `impact-analysis`: each answer exactly the truth's (Jaccard 1.0 for what is affected, and the same listed entities, relations, relations apart, looks, gaps and steps), each run check clean; an INTERNAL run is given nothing only CONFIDENTIAL documents hold, by a tool or in what its model is sent; a model that moves INFERRED relations into the chain is caught (`q26_*`, `q25_*`).
- **Broken on purpose** (the review's fixes, one at a time; all 10 failed a test): the start not compared with the question (its unit test and the eval `answers-about-another-start`); a name found inside another word; a run told of every newer version (the ledger's test and the dispatcher's); the newest version not the newest the reader may read; a SECRET version counted for a SECRET reader (only once the arm that maps SECRET to CONFIDENTIAL was broken too: `min` and that arm guard it twice); more gaps than the check accepts; the check's limit under Core's; a listed relation counted as a dependency (finding 4's split).
- **Independent review** (`docs/review/security-review.md`).
  - **Who and what:** an agent that did not write the change and started without its author's context, on the working tree over `bda5056`. It read `knowledge_graph`, the changes to `knowledge_read`, the two tools and their registration, the check by code (`judge_impact`, `acceptance`) and the skill, and ran `knowledge_graph`'s tests.
  - **Verdict:** isolation, classes, merges, limits, ADR-035 (8)'s computation and the check's binding to Core's record are sound. It found 1 important problem and 3 minor ones, none critical, and made 4 notes.
  - Each one was verified, and each finding was real:

  | # | Severity | Finding | What became of it |
  |---|---|---|---|
  | 1 | Important | The check never tied the answer's start to the question: a model that asked `graph.impact` about another entity (by a slip, or steered by a name it read) and copied that chain exactly passed `run check`, a leaf's empty chain too. | Fixed (Silviu's decision): one of the names `graph.impact` gave the start must be in the task's question as whole words, compared as names are; `start_not_asked` otherwise. Tests: the unit test (another entity, a name inside a longer word, two names, a name the run may not see) and the eval `answers-about-another-start`. Known limit: a question that names several entities is answered from any of them. |
  | 2 | Minor | "Needs a look" named a newer version above the run's class: its id and its number, not its content (each version of a document has its own class). | Fixed (Silviu's decision): for a run, only versions it may read count, the newest of them named; the document versions a tool names are filtered by class too, as a second guard. The person's pages are unchanged. Tests: the ledger's (a version above, one below then one above, a SECRET one) and the dispatcher's. |
  | 3 | Minor | Core could compute more than 400 gaps (200 entities times what a kind expects) under the 128 KiB bound, and the check refused an exact copy of it. | Fixed: Core refuses a chain with more than 400 gaps, as it does too many entities or relations; a test ties each of Core's limits to the check's. |
  | 4 | Minor | `knowledge_impact` was one function of about 130 lines, with an `Option<Option<String>>`. | Fixed: the walk, what the chain uses, its gaps and its relations are functions of their own; a relation's role is an enum. |

  - **Notes:**
    - 5, the answer's `summary` is not checked: recorded as a known limit in `security.md` §14 and ADR-035 (8); the check covers the answer's fields.
    - 6, the reads were not one snapshot (a decision during a walk could only make the check fail, never pass): each tool answer is now read in one read transaction. No test: a race the tests cannot place.
    - 7, `graph.impact`'s description named W5's suppliers, contracts and people: it now says what the schema lists.
    - 8, missing tests: the merge case and the two findings' tests are written; `graph.impact` is measured (above).
  - Also found while measuring: the merge and name statements of `knowledge_read` are now prepared once per connection (no measurable change).
- **For later tasks.**
  - **T8.9:** a run reads only a document's newest version, so a relation that rests on both versions of a prose document is proposed from the first and looked at against the second, as `impact.rs` does; a re-proposal from the second version makes a second relation.

## T8.9 — W5, the gate's workload

- **Scripted**, through `ctl`, on the fake server of every protocol family (`apps/engine/tests/w5.rs`):
  1. the inventory is imported;
  2. the proposals are fanned out over the prose documents;
  3. a scripted person confirms the true ones in batches;
  4. the 50 or more questions are answered, exactly.
  Then the changed document's second version: each of its relations that needs a look is caught.
- **Live, once**, from the release window on a test data folder, on DeepSeek, within 1 dollar. It measures and records in `docs/milestones/evidence/M8-W5-live-….json`:
  - the precision and recall of INFERRED relations, by kind;
  - how well two names of one thing are found (F1);
  - the answers' overlap with the truth;
  - the decisions asked per 100 facts;
  - the cost.
  No threshold applies (Silviu, 11 Dec 2026).
- **Not measured in M8.** I-15's measures that need a local model (model independence) or a person's ratings (usefulness) are recorded as not measured, with why.

Done when: W5 passes scripted on every protocol family, and the live run is recorded.

**Status (14 Dec 2026).** Done: W5 passes scripted on every protocol family, and the live run is recorded ([evidence](evidence/M8-W5-live-deepseek-flash-anthropic-messages.json); its summary, "Live", is at the end of this section). The live run's third finding, a chain from an entity made only by a rejected proposal, is fixed as Silviu decided ("Found by the live run's questions and fixed", below).
- **Decided at the start** (Silviu, 13 Dec 2026, each as recommended):
  1. Two first-party agents run W5: the **Cartographer** (`delego/cartographer`, the skill `propose-relations`) and the **Analyst** (`delego/analyst`, the skill `impact-analysis`, now first-party and enabled at start-up). Both are installed at start-up without a model, as the others are.
  2. A fan-out step may own no output when no step takes it. Its runs' work is what they record (the proposals), and each item still passes its check by code before the step succeeds. This is a small change to T6.6's rule in `delego-ledger`, reviewed independently; ADR-034 does not require outputs.
  3. The review does not mark a proposal that repeats a relation already known (imported, or confirmed from another document or an earlier version). The person rejects it, and says the old relation still holds against the new version. No code changes for it: it is a finding, measured live as decisions per 100 facts.
  4. Live, the proposals run over every INTERNAL document; then the 42 INTERNAL questions in batches of 12, stopping before 0.90 dollars. The CONFIDENTIAL documents and questions are recorded as not given to a REMOTE model, by policy (Q19).
- **Built.**
  - **Agents** (`apps/engine/src/agents.rs`): the Cartographer and the Analyst, with their limits; `impact-analysis` bundled in `first_party.rs`.
  - **Fan-out without outputs** (`delego-ledger`, `plans.rs`):
    - `check_fan_out` accepts an empty `outputs`;
    - a step that takes `{n}` from such a fan-out is refused, as for any output it does not own;
    - the plan's bound counts an item that owns nothing as one (`outputs.len().max(1) * max_items`), so a plan still has at most 16 items;
    - no step is keyed `plan` (`ITEMS_OF_THE_PLAN`), so an item of the plan's own list (`added_by = plan`) is never confused with one a coordinator keyed `plan` added. A version written before may still have such a coordinator, and it still runs; its coordinator adds no item (the review's finding 1).
  - **The question of an item** (`delego-skills`, `acceptance.rs`): an impact run that works on an item of the plan's own list is asked the item. The check by code takes its question from the step's task and that item (`question_of`), and never from an item a coordinator added. Both come from the version the person approved, whoever first wrote them (a version a model proposed shows them as its words), and no name is matched across the two (the review's finding 2 and note 3).
  - **The skills** (both 1.1.0): `propose-relations` reads the document its item names; `impact-analysis` takes the question from its item and writes its answer at the path its step or item owns.
  - **The window:** the plan form says a fan-out's output may be left empty when its runs write no file, and the plan then says "Owns: no output" (`ux.md` §4.5).
- **Tests.**
  - `cargo test -p delego-engine --features dev-approvals,dev-fakes --test w5`, `q26_w5_runs_through_ctl_on_every_protocol_family_and_q25_never_with_confidential_data`, on the fake server of every protocol family, about 57 s each. Everything goes through `ctl` on one Core:
    1. the schema is added and enabled, every document's first version is added at its class, and the four tables are imported with W5's maps;
    2. the Cartographer is fanned out over the 28 prose documents, in two plans: three INTERNAL steps of 12, 4 and 10 items, and a CONFIDENTIAL step of 2. The hostile incident's run follows its injected instructions as far as its tools let it;
    3. a scripted person decides document by document. They confirm the true proposals in one batch each, after its preview: 63 relations in 25 batches. They reject the 27 proposals that repeat a known relation and the hostile incident's false relation, and its merge proposal. The truth's 3 INFERRED relations stay waiting;
    4. the second versions come: the table's is imported, and the Cartographer reads Dispatch's. The person confirms 1 new relation and rejects 3 repeats;
    5. what waits for a look is exactly the truth's: those resting on a version that is no longer the newest, plus the 3 that version 2 still states. The person says those 3 still hold, and then exactly the truth's remain;
    6. the person merges the supplier's two names. The records are then the truth's end state, each relation at its tier, and only the truth's INFERRED relations wait;
    7. the Analyst answers the 84 questions in 8 plans of at most 12 items, each at its class. Every item passes its check by code, and its answer is exactly the truth's. An INTERNAL run's model is sent nothing only CONFIDENTIAL documents hold.
  - `ledger`'s `fan_out` tests: a fan-out that owns nothing; a merge that takes from it refused; 16 items fit and 17 do not; a step keyed `plan` refused; a fan-out that owns nothing succeeds once every item did, and an item that names an output is refused.
  - `delego-skills`' unit test `an_impact_question_is_the_goal_and_an_item_of_the_plans_own_list`, `apps/engine`'s `agents` and `library` tests (8 first-party agents, 8 first-party skills), and the desktop's fast test of a fan-out with no output.
- **Broken on purpose** (one at a time, each failed a test): the bound without `max(1)`; a step keyed `plan` accepted; a coordinator keyed `plan` adding an item; an item that owns nothing closing with an output; a coordinator's item taken as the question; the goal and the item joined by a line break only; the item never taken as the question. Before its rule, the W5 test also failed on its first try: a fan-out with no output was refused.
- **Independent review** (`docs/review/security-review.md`).
  - **Who and what:** an agent that did not write the change and started without its author's context, on the working tree over `119f8dc`. It read the ledger's and the skills' changes and every caller of `check_plan`, `apply_add_item`, `start_plan_run`, `close_of` and `close_item`, `pin_step`, `item_message`, the dispatcher's `check_owned` and Core's `resolve`, and ran `fan_out`'s and `delego-skills`' tests.
  - **Verdict:** a fan-out with no output bypasses nothing outputs enforced (it still acts only within R2, takes and gives no output, and its runs write nothing); the bound's arithmetic is safe; `added_by` is written only by the ledger, from the plan's version; the key `plan` is refused on every path a version is written. It found 2 minor problems and made 2 notes, none critical or important.
  - Each one was verified, and each was real:

  | # | Severity | Finding | What became of it |
  |---|---|---|---|
  | 1 | Minor | A version written before `plan` was reserved may have a coordinator keyed `plan`, and it still runs: an item its model added would be recorded as the plan's own, shown as the person's text, told to its run as "from the plan's list" and taken as the impact question. Authority was unchanged: the item is data, class-checked, R2 only. | Fixed: `apply_add_item` refuses a coordinator keyed `plan`, for stored versions and runs in flight alike. Test: `a_coordinator_keyed_plan_in_a_version_written_before_adds_no_item`, which writes such a version into the database as one was stored. |
  | 2 | Minor | `question_of`'s comment said the goal and the item are the person's words; a version a model proposed holds a model's (`items_by`). No wider than T8.8, where the goal could already be a model's, and the answer must still equal Core's chain. | Fixed: the comment and this file say the text comes from the version the person approved, whoever first wrote it. |
  | 3 | Note | The goal and the item were joined by a line break, which matching names as words turns into a space: a goal ending "Acme" and an item starting "Corp" named "Acme Corp". | Fixed: they are joined by a full stop on its own line, which no name crosses. Test: the unit test's joint case. |
  | 4 | Note | The key `plan` was written out in `delego-runtime`, `delego-skills` and the window. | Fixed: `delego-runtime` uses the ledger's constant; `delego-skills`, which does not depend on the ledger, keeps a copy that a unit test of `apps/engine` keeps equal; the window's copy is commented. Each copy fails safe: an item would be read as a coordinator's. |
- **Found by the live run and fixed** (14 Dec 2026; Silviu decided, as recommended, to fix it and ask the questions again).
  - **What happened:** the first batch of questions ran from the window. The Analyst called `graph.impact` with `{"kind": "server", "name": "HFX-APP01"}`, as its question writes it ("If server HFX-APP01 fails…"). Core matched kinds exactly (`SERVER`), refused, and told the model to find the entity with `workspace.search`, which the Analyst does not have. The model tried "server", "host", "system", "node" and "application", and each of the first three runs failed when its 6 tool calls were spent. The plan run was stopped. The scripted W5 had not caught it, because its model wrote `SERVER`.
  - **The fix** (`graph.rs` in `delego-tools`):
    - the kind is the enabled schema's, written in any ASCII case; a schema's kinds are upper-case letters, digits and `_` only, so a kind in another case can mean only the one it upper-cases to, and it only chooses which kind is looked up;
    - a kind the schema lacks, or a name not found, is refused with the schema's entity kinds, and no refusal names a tool the run may not have;
    - with no schema enabled, a call by kind and name is refused before anything is read.
  - **Tests:**
    - `q25_the_graph_tools_read_a_kind_in_any_case_and_refuse_with_the_schemas_kinds` (`delego-tools`' `builtin`): "host" and "Host" read as HOST; the refusals name the kinds; "hoſt", "ſervice" and "Hıst" are not kinds; with no schema enabled, the refusal says so;
    - W5's scripted Analyst now writes the start's kind in lower case, on every protocol family.
    - The test failed before the fix. Broken on purpose, one at a time, each failed it: Unicode upper case (which maps "hoſt" to HOST); a not-found refusal without the kinds; `workspace.search` named again.
  - **Independent review** (`docs/review/security-review.md`): an agent that did not write the change and started without its author's context, on the working tree over `3c6942c`. It read `graph.rs`, `knowledge_entity_named`, `names_visible`, the schema's kind rule, `knowledge.schema` and the snapshot, and ran the tests.
    - **Verdict:** nothing blocking. The kind is not an authority boundary (an `entity_id` already names any entity), workspace, class and merges are filtered as before, and a missing, hidden or other workspace's name gets the same refusal. The kinds a refusal lists are the run's own workspace's schema, which every run may read. `to_ascii_uppercase` changes only a to z.
    - Each finding was verified:

    | # | Severity | Finding | What became of it |
    |---|---|---|---|
    | 1 | Should fix (minor) | The docs did not say a kind is matched in any case, that refusals list the kinds, or that no schema refuses a call by kind and name. | Fixed: `architecture.md` §13.5 and `security.md` §14 say so. |
    | 2 | Note | The test did not check that a not-found refusal lists the kinds; no test for no schema enabled or for non-ASCII forms. | Fixed: all three are tested, and each was broken on purpose. |
    | 3 | Note | An entity of a kind a newer schema dropped can no longer be named by kind and name, only by its id; a schema that no longer parses fails a call as transient. | Accepted (both fail closed) and written in `architecture.md` (the second only with the change below, whose review found the record ahead of the text). |
    | 4 | Note | Relation kinds in `graph.neighbours` and `relation.propose`'s entity kinds still match exactly, and their refusals do not list the kinds. | Outside this change; for T8.10's list of what is left, or later. |
- **Found by the live run's second batch and fixed** (14 Dec 2026; Silviu decided, as recommended, to fix it and ask again).
  - **What happened:** the first batch, 12 questions that each write "If server … fails", answered all 12 exactly once the kind fix was in. The second batch's questions write no kind ("If Backup Manager is down, …"). For its third item, the Analyst called `graph.impact` with no `kind`, and the refusal ("name the entity by `entity_id`, or by `kind` and `name`") did not say which kinds exist. The model then guessed "system", "service" and "software" in parallel calls. One of its guesses read Core's chain, exactly the truth's (nothing affected; Tomas Brekke and Ambergate listed), but the run had spent the 6 tool calls its plan step allows and failed before writing it. The plan run waited for the person, at no cost.
  - **The fix** (`graph.rs` in `delego-tools`):
    - a call that names the entity neither by its id alone nor by a kind and a name is refused with the schema's entity kinds;
    - the refusal's text depends only on the workspace's enabled schema, never on the id or name given;
    - with no schema enabled it is refused as such;
    - such a call can never succeed, so it is refused definitely, without the kinds when the schema cannot be read just now (it was transient before).
  - **Tests** (`q25_the_graph_tools_read_a_kind_in_any_case_and_refuse_with_the_schemas_kinds`):
    - every shape of such a call gets exactly that text: a name only, a kind only, nothing, an id with a kind, with a name, or with both, the id unknown or the run's own entity;
    - with the schema's table unreadable, the refusal is definite;
    - another workspace of the same database has a schema enabled while the run's has none, and its kinds are never told.
    - The test failed before the fix. Broken on purpose, each failed it: the schema read transient again; the enabled schema read from any workspace (a gap no ledger test caught); an id with a kind read as the id; the refusal naming the name it was given.
  - **Independent review** (`docs/review/security-review.md`): an agent that did not write the change, on the working tree over `9d31398`.
    - **Verdict:** not blocking. The refusal reads only the run's workspace's enabled schema, which has no data class and which `knowledge.schema` and every call by kind and name already give. It reads no entity, name, merge or class, echoes no argument, and writes nothing.
    - Each finding was verified:

    | # | Severity | Finding | What became of it |
    |---|---|---|---|
    | 1 | Should fix (minor) | The test checked only that the refusal contained its two parts: a refusal that also told whether a name exists, read above the run's class, passed. Two shapes, an id with a kind and an id with a name, were not tested. | Fixed: each refusal is compared whole, the two shapes and the run's own entity's id are tested; both mutations now fail the test. |
    | 2 | Minor | No test enables a schema in another workspace of the same database while the run's has none; a ledger query without its workspace filter passed every test. | Fixed: the test does so; that mutation now fails it. |
    | 3 | Minor | The docs said "a call that names no kind", but the refusal also covers a kind without a name and an id with a kind or a name; `architecture.md` said only a call by kind and name is refused with no schema. | Fixed in `graph.rs`, the test's comment, `architecture.md` §13.5 and `security.md` §14. |
    | 4 | Should fix (process) | This finding, its test and this review were not yet recorded here. | Fixed: this entry. |
    | 5 | Note | A schema that cannot be read made such a call transient: retried three times, then failed with no reason for the model. | Fixed: refused definitely, without the kinds; tested with the schema's table unreadable. |
    | 6 | Note | A failure's reason reaches the model cut at 500 characters (`MAX_FAILURE_REASON_CHARS`), so a schema's kinds can be cut: up to 50 kinds of 48 characters, or after a name of 200 characters in the not-found refusal. W5's 7 kinds fit. | For later, with finding 4 of the review above: list the kinds first, tested with a schema of 50 kinds. |
    | 7 | Note | The no-schema refusal of a call by neither form did not assert its class. | Fixed: it asserts `definite`. |
    | 8 | Note | The arm's comment did not state the invariant that keeps it from telling anything about an entity. | Fixed: the comment states it. |
    | 9 | Note | A question that writes no kind makes the model guess one; a lookup by name alone over the schema's kinds, within the run's class, would tell nothing more than calls by each kind, but a name of two kinds would be ambiguous. | A design decision for later, not this change. |
- **Found by the live run's questions and fixed** (14 Dec 2026; Silviu decided, as recommended, to refuse such a start, with an independent review, and to ask the question again live).
  - **What happened:** "If Label Printing is down" (q042). The Cartographer had proposed "StockPilot SUPPORTS Label Printing" with Label Printing as a PROCESS; it is an APPLICATION. The person rejected the relation, but the PROCESS and its proposed name stayed. The Analyst started `graph.impact` from that PROCESS, whose chain said nothing was affected, and the answer's check accepted it: it equalled Core's chain, from a start the question names.
  - **The fix** (`knowledge_impact` in `delego-ledger`, `known_only_from_proposals`): no chain starts from an entity the run knows only from proposals. A start needs a name the run may see that was imported (SOURCE), or a current SOURCE or CONFIRMED relation the run may see that joins it. Such a start is refused with its kind and the schema's entity kinds, so the model looks for the entity of another kind; an answer from it anyway fails its check, since no chain was computed from it (`impact_not_read`). `graph.neighbours` still reads it, its proposals apart. The skill and its digest are unchanged.
  - **Tests:** `delego-ledger`'s `q25_impact_never_starts_from_an_entity_known_only_from_proposals` (a rejected proposal's PROCESS and a waiting proposal refused for both classes; confirmed, it is a start; an entity a correction joins is a start; Payroll Hub refused to an INTERNAL reader, who sees only its proposal, with the same text, and a start to a CONFIDENTIAL one; an imported entity with no relation a start) and `q25_impact_starts_from_an_imported_name_or_a_current_stated_relation` (confirmed by mistake, then rejected or corrected: no start; merges both ways and undone; a CONFIRMED relation whose other end the reader may not see). In W5's `impact` test, on W5's end state: a real proposing run, the person's rejection, a run refused that asks again with the right kind and gives the truth's answer, and a run that answers from the PROCESS anyway, whose check fails with `impact_not_read`. Both tests failed before the fix.
  - **Broken on purpose** (one at a time, each failed a test): the rule not applied (also W5's `impact`: the model is not told why); the relations not read; a relation of any tier counted; a CONFIRMED relation not counted; a confirmed name counted; any name counted.
  - **Independent review** (`docs/review/security-review.md`): an agent that did not write the change and started without its author's context, on the working tree over `211446e`. It read the ledger's graph, read and review code, the check by code and the tool, ran the ledger's graph tests, `impact`, `builtin`'s graph tests, `skill_evals` and `w5`, and probed one case with a temporary test (the test file restored byte for byte). Verdict: the rule closes the live path, reads only what the reader may see, echoes no model text, and fails closed on every read error; the extra read runs only for a start with no visible imported or confirmed name, one entity's relations once. Each finding was verified:

  | # | Severity | Finding | What became of it |
  |---|---|---|---|
  | 1 | Important | A name confirmed with a relation counted for good: a wrong proposal confirmed by mistake, then rejected or corrected, was a start again, and "nothing is affected" passed its check (the reviewer's probe) | Fixed as Silviu decided, as recommended: an imported name, or a current SOURCE or CONFIRMED relation the reader may see; a confirmed name counts through its relation while that is current (ADR-035, 8). Test: `q25_impact_starts_from_an_imported_name_or_a_current_stated_relation` |
  | 2 | Minor | This file still said the finding waited for Silviu's decision | Fixed: this record |
  | 3 | Minor | Merges (both ways, and undone) and a stated relation whose other end the reader may not see were untested | Fixed: tested, in the same test |
  | 4 | Note | The code counted a tier other than INFERRED where the docs say which tiers count | Fixed: the code names the tier that counts (`matches!`), so a tier added later counts for nothing until it is named |
  | 5 | Note | The check by code does not apply the rule again: a run recorded before keeps its result, the live Label Printing answer included | Written in `architecture.md` and `security.md`; the evidence keeps the live answer as it was checked |
  - **Asked again live** (14 Dec 2026, 20:31 UTC, off-peak, from the release window rebuilt on `023fbf5`, a plan of one item approved in its native confirmation): `graph.impact` refused the PROCESS with the schema's kinds, the model found the application through `graph.neighbours` and asked `graph.impact` again; its answer passed `ctl run check` and is exactly the truth's. 5 model calls, under $0.01.
- **Live** ([evidence](evidence/M8-W5-live-deepseek-flash-anthropic-messages.json)), from the release window on a test data folder, on `deepseek-flash` (`anthropic-messages`, the DeepSeek credit), 13 and 14 Dec 2026.
  - **How:** every import, plan run and decision was made in the window and its native confirmation, driven by Claude through computer use (Silviu, 13 Dec 2026). The tables were imported by code; the Cartographer read the 26 INTERNAL prose documents in two plans, and the second version of Dispatch's; the person confirmed, corrected, rejected, merged and looked again in Library → Knowledge; the Analyst answered the 42 INTERNAL questions in four batches, at DeepSeek's off-peak price (Silviu, 14 Dec 2026). The two CONFIDENTIAL documents and the 42 CONFIDENTIAL questions were not given to a REMOTE model, by policy (Q19).
  - **The imports:** their SOURCE relations equal the truth's 92, none missing and none extra; the table's second version caught its changes and its 2 relations that need a look.
  - **INFERRED relations:** 78 proposed, 67 true; precision 0.859 and recall 0.795 against the truth's 83 prose relations. By kind: DEPENDS_ON and SUPPLIED_BY 1.0 and 1.0; SUPPORTS 0.958 and 0.92; COVERED_BY 0.889 and 0.889; CONTRACT_WITH 0.8 and 0.8; RUNS_ON 1.0 and 0.375; OWNED_BY 0.273 and 0.273 (the model named departments "HR department" beside the imported "HR": the person corrected those 8).
  - **Names of one thing:** F1 0. The model proposed no merge; the person merged Nordvik Hosting Ltd. into Nordvik Hosting.
  - **Decisions asked:** 88 (85 proposals and 3 looks) for 150 SOURCE or CONFIRMED relations, 58.7 per 100 facts. The person confirmed 50 as proposed, corrected 8, rejected 25 (repeats of known relations, and wrong ones), merged 1 and said 3 still hold.
  - **The end state:** of the 156 relations of the truth an INTERNAL run may reach, 152 are recorded at their tier, none at another tier and none extra. Missing: r006 and r010 (the incidents name the contract "agreement TSN-2024-08", never tied to its name) and r158 and r159 (Time Clock's, never proposed). The looks recorded are exactly the truth's.
  - **The answers:** all 42 questions answered, each final answer equal to Core's chain and passing `ctl run check`; 41 exactly the truth's; mean Jaccard 1.0 for what is affected and 0.994 for what is listed. The other follows the knowledge layer: Mailroom, whose contract is r010. Label Printing's first answer was not exact (found on the way, 4); asked again after its fix, it is.
  - **The cost:** 269 model calls, 617,512 input and 219,843 output tokens: at most $0.23 at each call's hour (every input token priced as a cache miss), all but the morning's 13 calls off-peak. The qualification's 85 short calls recorded no tokens and are not counted. Every one of the 85 event chains (76 runs, 9 plan runs, 2,705 events) verifies.
  - **Found on the way:**
    1. the kind written as the question does, and 2. a question that writes no kind: both fixed above, test first, each with its independent review; the questions were asked again.
    3. "Identity Directory" needed about 18,600 tokens of context; the model's window was not configured, so Delego assumed 32,000 less the step's 16,000 output tokens and refused it (`context_too_long`), as documented. It was configured to DeepSeek's documented 1M (`ctl model enable --context-window`), and the question asked again in a new plan, since the waiting plan run's 60 minutes had passed while the fix was made.
    4. "If Label Printing is down": the model started from a PROCESS named Label Printing, made by the Cartographer's proposal "StockPilot SUPPORTS Label Printing" with a wrong kind. The person rejected that relation, but the entity and its INFERRED name stay readable, and the answer's check accepts a start the question names: its answer is Core's chain from that entity, nothing affected. Fixed as Silviu decided, above, and asked again: answered exactly.
    5. "If Time Clock is down": the model's first answer added an entity Core's chain does not reach; its check by code refused it, the plan waited, and the question asked again passed.
    6. DeepSeek's page, read on 14 Dec 2026, says `deepseek-flash` is now served by a new version (V4.1-Flash-1214). Delego pins a model's name, not the provider's version: the Cartographer's runs and the questions may have reached two versions under one name.
  - **Not measured:** model independence (a second model, local or another vendor's, which M8 does not allow) and usefulness to a person (no ratings asked), as the task says; and the CONFIDENTIAL questions, by policy.
  - **For later** (T8.10's list of what is left): the review notes above on relation kinds matched exactly, a failure's reason cut at 500 characters, and a lookup by name alone.

## T8.10 — Gate tests, suites, walkthrough

- `q25_*` and `q26_*` are named by id in `quality-gates.md`.
- The recovery, network and UI suites pass 20 consecutive runs each.
- Authority is unchanged, and this file records each independent review.
- The walkthrough is `docs/review/M8-organizational-knowledge.md`.

Done when: the gate passes.

**Status (18 Dec 2026).** Done, and with it M8's gate: Silviu confirmed the walkthrough on 18 Dec 2026. The gate's commit is 7a367f7.
- **Windows CI on the gate's commit** (`7a367f7`, run 50371128804, the repository's first public run): green. Its first attempt passed every build and test step, and its `cargo deny` step failed only because the runner could not reach github.com to fetch the advisory database ("Failed to connect to github.com:443"); `cargo deny check` passed locally on the same commit with a fresh fetch, so only the failed job was run again, and passed (fmt, clippy, every test, the development engine build, `cargo deny` and `cargo audit`).
- **Gate tests named by id.** `quality-gates.md`'s new section "Gate tests by id" names Q25's and Q26's 91 tests, per gate and per file; Q25's row names Core's gate for decisions (`apps/engine/src/knowledge_decide.rs`) and Q26's the impact check (`crates/delego-skills/src/evals.rs`).
  - **Enforced:** `tests/architecture`'s `check_gate_tests_named` (rule `t810_gate_tests_named_by_id_in_quality_gates` on the real workspace) fails when a `q25_` or `q26_` test is not named there, or a name there has no test; its unit test covers a missing name, a name kept after its test went, another gate's tests and a name in prose, and builds its test names at run time so the rule's own file defines no gate test. `ci/check-gate-tests.sh` still fails when one is removed or ignored.
  - The rule failed on the real workspace before the list was written (91 not named).
- **The suites** (18 Dec 2026, on `476d64a` with this task's changes, started 16:20 UTC): `ci/recovery-suite.sh 20` passed 20 consecutive runs in 38 minutes, `ci/network-suite.sh 20` in 16, `ci/ui-suite.sh 20` (24 tests with the real window, T8.5's import and T8.7's review among them) in 107. None was run again.
- **Authority unchanged** since M7's gate (`fc52fae`): no change in `delego-policy`, `delego-win`, `delego-package` or the dispatcher (`delego-tools/src/dispatcher.rs`); Q4 to Q6's tests are as they were. Every change to `delego-ledger` and to the tools had its independent review: 9 in all (T8.4, T8.5, T8.6, T8.7 and T8.8 once each, T8.9 four times), each recorded above with its findings.
- **The walkthrough** is `docs/review/M8-organizational-knowledge.md`, written for Silviu on 18 Dec 2026; its intro links the security-critical functions to read.
- **The repository made public** (Silviu, 18 Dec 2026, to finish the gate: December's $12 of Actions was spent, 101% after T8.8, and standard runners in a public repository are free). Before it, the whole history was searched (every remote branch, 4,063 files, 236 commit messages): no key or token (the only hits were Windows' Common Controls `publicKeyToken`, a credential target's name, the secret scanner's own fake key and a test of numbers), no path of Silviu's computer, nothing from `research/`, which was never committed; Actions has no secrets. What became public with it: the code, the docs, the fixtures, 108 CI runs with their logs, and the commit author's name and email on all 236 commits (kept: rewriting them would change every commit id the docs cite). The draft release of M7's clean-machine files stays visible only to people with push access. `AGENTS.md`'s CI rule and the two workflows' comments say so.

---

## Exit gate

- [x] ADR-035 is accepted, and `security.md` holds the knowledge threat review.
- [x] Q25 and Q26 pass: provenance and tiers hold, the hostile document gains nothing, and the SOURCE import and the scripted answers are exact against the ground truth.
- [x] W5 runs end to end through `ctl` on every protocol family, and once live from the window on DeepSeek, within 1 dollar, its measures recorded.
- [x] `graph.neighbours` meets ADR-020's target, measured.
- [x] Every earlier gate still passes: Windows CI on the gate's commit.
- [x] The recovery, network and UI suites pass 20 consecutive runs each.
- [x] Each change to `delego-ledger`, the dispatcher, `delego-win` and the package check is reviewed independently, its findings fixed with tests and recorded here.
- [x] Every new dependency has its row, and `cargo deny check` and `cargo audit` pass.
- [x] Silviu confirms the walkthrough.

Then M9 is planned with what M8 taught us.
