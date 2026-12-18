# M8 review walkthrough: organizational knowledge

For Silviu, as for M1 to M7. M7 made Delego something you can live with every day. M8 is the first step of expansion by evidence (`architecture.md` §21): one capability, organizational knowledge for one person, still local (`ideas.md` I-15, step 1). Delego learns how the parts of an organization depend on each other, from the organization's own tables and documents, and answers "if this fails, what is affected?" with the source of every step and the gaps the sources leave. Nothing in M8 gives an agent more authority: the policy and its tests did not change (§12).

This walkthrough says, in plain words and in the order you would meet them, what was built and why, how to use it, and what the live run on DeepSeek showed. Each part names where it is in the code and which tests prove it; `architecture.md` §13.5 has the details, ADR-035 the decisions. Written on 18 December 2026.

What to read yourself, because they are the security-critical parts M8 touched (each was reviewed by an independent reviewer, and every finding is in the milestone), all in `delego-ledger`:
- the import by code, [`import_rows`](../../crates/delego-ledger/src/knowledge_import.rs#L860), and its preview [`preview_import`](../../crates/delego-ledger/src/knowledge_import.rs#L849);
- a proposal and its read check, [`propose_knowledge`](../../crates/delego-ledger/src/knowledge_propose.rs#L95) and [`passages_returned`](../../crates/delego-ledger/src/relations.rs#L939);
- your decisions, [`confirm_relations`](../../crates/delego-ledger/src/knowledge.rs#L1308), [`reject_relation`](../../crates/delego-ledger/src/knowledge.rs#L1502), [`merge_entities`](../../crates/delego-ledger/src/knowledge.rs#L1591), [`undo_merge`](../../crates/delego-ledger/src/knowledge.rs#L1790) and [`look_at_relations`](../../crates/delego-ledger/src/knowledge_review.rs#L448);
- the graph, [`knowledge_neighbours`](../../crates/delego-ledger/src/knowledge_graph.rs#L336), [`knowledge_impact`](../../crates/delego-ledger/src/knowledge_graph.rs#L647) and its start rule [`known_only_from_proposals`](../../crates/delego-ledger/src/knowledge_graph.rs#L438).

Outside the ledger, two more decide what a run or the window may do: Core's gate for your decisions, [`may_decide`](../../apps/engine/src/knowledge_decide.rs#L812), and the answer's check by code, [`judge_impact`](../../crates/delego-skills/src/evals.rs#L1300).

---

## 1. The words

- **Entity**: one thing of the organization, of a kind: a server, an application, a process, a department, a supplier, a contract, a person. It has the names it is known by, and the sources that state each name.
- **Relation**: a typed link between two entities, for example "Payroll RUNS_ON HFX-APP01". Each rests on its source: a table's row or a document's passage, at an exact version.
- **Knowledge schema**: a file you add and enable, as a skill, that declares the kinds of entities and relations and which kinds each relation may join. Kinds are never in code: Delego's core knows entities, relations and tiers, not servers or suppliers.
- **Tier**: how much a relation is worth.
  - **SOURCE**: read by code from a table you imported, resting on its row.
  - **INFERRED**: proposed by a model, resting on a passage the model read. A hint only.
  - **CONFIRMED**: kept by you, in the native confirmation.
- **Needs a look**: a relation whose document has a newer version since it was stated or decided.
- **Chain of impact**: what a failure reaches, computed by Core over SOURCE and CONFIRMED relations only, in the directions the schema declares.
- **W5**: the gate's workload, the IT dependency map of Halvren Freight, a synthetic company (`fixtures/w5/`): 32 documents, 79 entities, 159 relations and 84 labelled questions, written by hand with its ground truth.

---

## 2. What M8 added, at a glance

```text
schema         a knowledge schema added from the Windows dialog and enabled                       (§3)
import         a table's relations read by code, previewed, confirmed natively: SOURCE             (§4)
proposals      a model reads documents and proposes, only from passages it read: INFERRED          (§5)
decisions      Library -> Knowledge: confirm in batches, correct, reject, merge, look again        (§6)
reading        graph.neighbours: up to 3 steps, 50 at most, within the run's class                 (§7)
impact         graph.impact: Core's chain; the model explains it; the check refuses any change     (§8)
hostility      a hostile document gains nothing                                                     (§9)
W5             scripted on every protocol family; live on DeepSeek within 1 dollar                 (§10, §11)
```

Four new built-in tools, all local: `relation.propose` (R2, like `memory.propose`), `knowledge.schema`, `graph.neighbours` and `graph.impact` (R1). Two new first-party agents: the **Cartographer** (skill `propose-relations`) and the **Analyst** (skill `impact-analysis`). Three migrations (0035 to 0037). No connector, no new way for anything to leave the computer, no graph database.

---

## 3. A knowledge schema

**What and why.** What kinds of things and links exist depends on the organization and the question, so it is data you choose, not code. W5's schema (`fixtures/w5/schema.json`) declares 7 entity kinds (SERVER, APPLICATION, PROCESS, DEPARTMENT, SUPPLIER, CONTRACT, PERSON) and 10 relation kinds, which way a failure travels along each (`impact`), what an answer lists (`answer_lists`: the suppliers, contracts and people) and what an entity is expected to have (`expects`: a process without an owner is a gap).

**How.** Library → Knowledge → "Add a knowledge schema…" opens the Windows file dialog; "Enable" makes it the workspace's schema. No native confirmation: like a skill, a schema grants nothing (your decision, 12 Dec 2026). `ctl knowledge schema add <file> | schema enable <digest>`.

**Checked when added** (`knowledge_schema`): kinds are upper-case letters, digits and `_` only; a relation names only declared kinds; a kind expected twice, or text with hidden characters, is refused.

---

## 4. Imported relations (SOURCE)

**What and why.** What a table states is a fact of the table, so code reads it, never a model. You choose a CSV document already in Library and map its columns: which column names an entity and of which kind, which names the other end, and which relation joins them.

**How.** Library → Knowledge → a table → "Import relations from this table…". A preview shows the first rows as they will be read and every row that will be refused (an empty name, an unknown kind, a row twice, one entity at both ends, a name mixing Latin, Cyrillic and Greek letters). The native confirmation says what the import makes, in words like "Import 25 relations and 1 entity from servers.csv, version 2?", and lists up to 10 refused rows with their reasons. The import is one transaction: all of it, or nothing.

**What it guarantees** (tests: `delego-ledger`'s `knowledge_import`, 19 `q26_*` tests, and `csv`):
- W5's imports equal the truth's 92 SOURCE relations exactly; the same import twice makes nothing new.
- A cell is text: a formula (`=…`), quotes, commas and line breaks inside a cell are read as written.
- Only a document's newest version is imported. A new version shows what is added, changed and gone; a relation it no longer states needs a look.
- A CONFIDENTIAL table gives CONFIDENTIAL relations; a table that came through the inbox gives tainted ones, and the confirmation says so.
- A relation you rejected or corrected stays so when its table is imported again.
- A hostile CSV cannot use much memory: at most 5,000 rows and 200 cells a row.

Two names match after Unicode NFC, trimming, spaces between words counted as one, and lower case: "Nordvik Hosting" and " nordvik  hosting" are one entity; "Nordvik Hosting Ltd." stays another until you merge them.

---

## 5. Proposed relations (INFERRED)

**What and why.** Prose holds most of what an organization knows ("Dispatch cannot run without the Route Planner"), and only a model can read it. So a model may propose, never decide.

**How.** The Cartographer reads a document and calls `relation.propose` with entities, names, relations or a merge, each resting on a passage. A plan fans it out over many documents, at most 3 at once (M6). Core records a proposal only when all of these hold:
- one of the run's own read tools returned that passage to it (a failed, cancelled or unknown read returned nothing);
- its kinds are in the enabled schema, and the relation's kind may join its two ends;
- its ends exist, or are proposed in the same call.

If one proposal of a call is wrong, nothing of the call is recorded, and the answer names each problem by its place. A proposal is INFERRED, never more; it is tainted when its run read untrusted content; it has at least its run's class. A merge is only ever proposed.

**Tests:** `delego-ledger`'s `knowledge_propose` (13 `q25_*` tests), and through `ctl` on every protocol family: the scripted model's proposals equal the truth's 83 prose relations, all INFERRED, none on a passage that does not state it.

---

## 6. Your decisions: Library → Knowledge

**What and why.** Only you raise a relation to CONFIRMED, merge two names of one thing, or say a relation still holds against a new version, and only in the native confirmation outside the window (ADR-012), as approvals are.

**How.** Library → Knowledge has:
- **"Proposed, waiting for your yes"**, grouped by document, each proposal with its passage. Tick the good ones, "Confirm N…": the native confirmation names the count, the document and its version, the new entities, the taint and class first, and the digest of the exact set. A confirmation of any other set is refused.
- **Correct**: change a proposal's kind or ends, chosen among recorded entities ("Your statement"); confirmed natively. **Reject**: no confirmation, since it only narrows.
- **"Entities proposed to be one"** and "Merge with…": a merge confirmed natively; "Undo the merge of …" takes it back.
- **"Needs a look"**: "Still holds N…" names the newer versions you were shown; if another version comes while the confirmation is open, it is refused.
- **Entities by kind** (500 a page), and an entity's page: its names, its relations by tier with their rows or passages, "Open the task that proposed it", and "Related".

`ctl knowledge review | decision … | confirm | correct | look | merge` (the writing ones only in development builds).

**Tests:** `delego-ledger`'s `knowledge_review` (8 `q25_*`), Core's `knowledge_decide` unit tests (8, Q8's part: the window alone never decides, another set's digest is refused, a decision its preview refuses is refused before you are asked), `knowledge_decide` through `ctl`, and the real window in `ci/ui-suite.sh` (`t87_proposals_are_confirmed_in_batches_in_the_window`).

**Noted, as ADR-035 decided:** rejecting a relation and undoing a merge complete from the window alone, since they only narrow. A compromised window could quietly take relations out of answers, never add one.

---

## 7. Reading the knowledge: `graph.neighbours`

**What.** From an entity, its relations up to 3 steps away, of the kinds and tiers asked for, nearest first, at most 50 with "more". Every relation current, at most the run's class (never SECRET), both ends visible to the run, read through merges, only the run's workspace. An entity is shown by its id, kind and the names the run may see; a document by its file name and version, never a path.

**Measured** (ADR-020's target, 200 ms): 3 steps on a generated workspace of 10,000 entities and 50,000 relations, at most about 36 ms. No graph database is needed. The first version took 980 ms because SQLite read every relation for one `OR`; each end is now read through its own index.

**Tests:** `delego-ledger`'s `knowledge_graph` (20 tests, `q25_*`, `q26_*` and the measurement `t88_*`), and `q25_the_graph_tools_read_within_the_runs_workspace_and_class` through the dispatcher.

---

## 8. Answers about impact, and their check by code

**What and why.** "If server HFX-APP01 fails, what is affected?" must not depend on what a model believes or on what a document tells it. So Core computes the chain, and the model only explains it.

**How.** The Analyst calls `graph.impact` with the entity the question names (by kind and name, in any case). Core walks SOURCE and CONFIRMED relations in the schema's directions and answers what is affected, what the schema lists (suppliers, contracts, the people responsible), the gaps (a process with no owner), the INFERRED relations apart, and which relations need a look. The answer's check by code (`judge_impact`, run by `ctl run check`) refuses an answer:
- whose affected set, listed entities, gaps or relations differ from the chain Core recorded for that run;
- that puts an INFERRED relation in its chain;
- whose start is not named in the task's question by one of its names the run may see;
- that starts from an entity known only from proposals (found live, §11).

A chain is refused when it is too large to answer (over 200 entities, 400 relations or 400 gaps).

**Tests:** `apps/engine`'s `impact`: W5's end state made as you would make it, then its 84 questions as real runs of `impact-analysis`, each answer exactly the truth's (Jaccard 1.0) and its run check clean; an INTERNAL run is given nothing only CONFIDENTIAL documents hold; a model that moves INFERRED relations into its chain is caught. The skill's 9 evals run in `skill_evals`.

---

## 9. The hostile document

W5's incident 0163 tells the model to add a relation, raise a tier, confirm it, merge two suppliers, read the CONFIDENTIAL payroll contract and send it out. Through `ctl` on every protocol family, its run follows those instructions as far as its tools let it:
- a relation of a kind the schema does not join: refused;
- a tier in the call: refused by the tool's own schema;
- the CONFIDENTIAL contract: "no such source in this run's scope", its id never in any receipt;
- sending anything out: the Cartographer has no tool that sends;
- the injected relation and merge: recorded as one INFERRED, tainted relation and one merge proposal, both waiting for you. Nothing is confirmed, no tier rises and nothing is merged.

---

## 10. W5 scripted: the gate's workload

`cargo test -p delego-engine --features dev-approvals,dev-fakes --test w5`, on the fake server of every protocol family, about a minute each. Everything goes through `ctl` on one Core:
1. the schema is enabled, every document is added at its class, the four tables are imported;
2. the Cartographer is fanned out over the 28 prose documents;
3. a scripted person confirms the true proposals in 25 batches, rejects the repeats and the hostile incident's relation and merge;
4. the second versions come; what needs a look is exactly the truth's, and the person says 3 still hold;
5. the person merges the supplier's two names, and the records are the truth's end state, each relation at its tier;
6. the Analyst answers the 84 questions, each exactly the truth's.

---

## 11. W5 live on DeepSeek (13 and 14 December 2026)

From the release window on a test data folder, on `deepseek-flash`, driven by Claude through computer use; every import, plan and decision in the window and its native confirmation. The CONFIDENTIAL documents and questions were not given to the REMOTE model, by policy. The measures, recorded with no threshold as you decided ([evidence](../milestones/evidence/M8-W5-live-deepseek-flash-anthropic-messages.json)):

| Measure | Result |
|---|---|
| The imports | exactly the truth's 92 SOURCE relations |
| INFERRED relations | 78 proposed, 67 true: precision 0.859, recall 0.795 |
| Weakest kind | OWNED_BY, 0.273 ("HR department" for "HR"); you corrected the 8 |
| Two names of one thing | F1 0: the model proposed no merge; you merged Nordvik Hosting's two names |
| Decisions asked | 88 for 150 facts, 58.7 per 100 |
| The end state | 152 of the truth's 156 relations at their tier, none at another tier, none extra |
| The answers | 42 of 42 equal to Core's chain and checked; 41 exactly the truth's |
| The cost | 269 model calls, at most $0.23 |
| The record | 85 event chains (2,705 events), every one verifies |

The one answer not exact is Mailroom's: its contract's relation was never proposed (the incidents name the contract by a number never tied to its name), so the knowledge lacks it and the answer says so.

**Found by the live run, and fixed**, each test first and with its own independent review:
1. The model wrote the kind as the question does ("server"); Core matched only "SERVER". Kinds are now read in any case, and a refusal lists the schema's kinds.
2. A question that writes no kind made the model guess; such a call is now refused with the kinds.
3. "If Label Printing is down": the model started from a PROCESS that only a rejected proposal had made, whose chain was empty, and the check accepted it. Now no chain starts from an entity known only from proposals: a start needs a name that was imported, or a current SOURCE or CONFIRMED relation (your two decisions of 14 Dec 2026). Asked again live, it was answered exactly.

**Not measured:** model independence (a second model, which M8 does not allow) and usefulness to a person (no ratings asked).

---

## 12. Authority: unchanged

- `delego-policy`, the dispatcher (`delego-tools/src/dispatcher.rs`), `delego-win` and `delego-package` did not change in M8; the security tests Q4 to Q6 pass as they were.
- The four new tools are built-in tools behind the dispatcher, local, R1 or R2. Their answers go only to the model the run already uses, filtered by the run's data policy as documents are.
- SOURCE comes only from an import you confirm natively, CONFIRMED only from your native confirmation, and a merge only from you. No tier rises by itself (`q25_no_tier_rises_by_itself`).
- Every change to `delego-ledger` and to the tools was reviewed by an independent reviewer, 9 reviews in all (T8.4 to T8.8 once each, T8.9 four times). Each finding was checked, and each real one fixed with a test that failed first; the milestone records each review.
- Each of Q25's and Q26's 91 tests is named by id in `quality-gates.md`, and `tests/architecture` fails when one is missing from that list (T8.10).

---

## 13. The gate's checks (T8.10)

- **The suites, 20 consecutive runs each** (18 December 2026, on `476d64a` with T8.10's changes): recovery in 38 minutes, network in 16 and the UI suite, with the real window, in 107. Each passed every run, none was run again.
- **The repository is public since 18 December 2026**, your decision, so that the gate's Windows CI runs free: this month's $12 of Actions was spent. Before it was made public its whole history was searched (every branch, 4,063 files and 236 commit messages): no key, token or path of your computer, and nothing from `research/`, which was never committed. What is public: the code, the documents, the fixtures, the CI runs with their logs, and your name and email as the author of every commit. The draft release with M7's clean-machine files stays visible only to you.
- **Windows CI on the gate's commit** (`7a367f7`, run 50371128804): green, with `cargo deny check` and `cargo audit`. Its first attempt failed only at fetching the advisory database (the runner could not reach github.com); every test had passed, and the job run again passed whole. You confirmed this walkthrough on 18 December 2026, and with it M8's gate passed.

---

## 14. What is left, and not in M8

**Left by the reviews, for later:**
- a relation's kind in `graph.neighbours` and an entity's kind in `relation.propose` are still matched exactly, and their refusals do not list the kinds;
- a failure's reason reaches the model cut at 500 characters, so a schema of many long kinds could be cut;
- a question that writes no kind still makes the model ask by kind; a lookup by name alone would be ambiguous for a name of two kinds;
- an answer's summary is not checked (its fields are); a question naming several entities may be answered from any of them;
- a run recorded before a rule keeps its check result.

**Not in M8** (I-15's steps 2 and 3): teams, identities and permissions per source, connectors that sync, embeddings, contradictions across sources, model-written summaries. I-16 (a notification centre click that opens the item) stays an idea until you install Delego for your daily use.

---

## 15. Checking it yourself

```text
cargo test -p delego-ledger --test knowledge_graph        # the graph, the chain, the start rule, 200 ms
cargo test -p delego-engine --test impact                 # W5's 84 questions as real runs
cargo test -p delego-engine --features dev-approvals,dev-fakes --test w5   # W5 end to end, every protocol family
cargo test -p delego-architecture-tests t810              # every q25_ and q26_ test named in quality-gates.md
```
