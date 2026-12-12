# W5: a synthetic company and its ground truth

M8's gate workload (`docs/milestones/M8-organizational-knowledge.md`, T8.3; ADR-035). Halvren Freight, a small freight company, is synthetic: no real company and no real person. Its suppliers, contracts and people are invented, and every e-mail address is under `.example`. The documents describe its IT. The truth says what they state, and the questions ask what a failure affects.

Only tests read `truth.json`, to measure. The documents are added to a workspace as any document is. `schema.json` is W5's knowledge schema, added and enabled like a skill.

## Files

- `documents/`: 32 documents, 34 files.
  - **Tables (CSV).** The inventory of servers, the inventory of applications in two versions, the organization chart and the heads of departments.
  - **Prose (Markdown).**
    - 12 process descriptions; Dispatch in two versions.
    - 6 supplier contracts.
    - 3 IT notes and the minutes of an IT meeting.
    - 6 incident tickets.
- `schema.json`: the kinds of entities and relations.
  - For each relation kind: the ends it may join, and either the direction a dependency runs (`impact`) or which end an answer lists for an entity of the chain (`answer_lists`).
  - For each entity kind: the relations it is expected to have (`expects`).
- `truth.json`: the ground truth.
  - `documents`, with their classes and versions.
  - `imports`, the column maps.
  - `entities`, `merges` and `relations`.
  - `not_stated`, `hostile` and `questions`.

## Sources

- **A row** is the line number in its file: the header is row 1, the first data row is row 2. It names the import map that reads it.
- **A passage** is the 0-based ordinal of `delego_retrieval::passages_of`, the paragraph Core gives a model, with a quote the passage holds.
- A relation `rests_on` the sources Delego records for it in the end state below. `also_stated_in` lists other passages that say it, which a model may propose correctly.
- `not_stated` lists passages a careful reading must not turn into the relation named: a negation, a plan, a question, or someone who only takes part. A relation may still be true from another source. Fleet Tracker supported Dispatch in version 1.
- **Names.** A cell matches an entity of the map's kind when the two are equal after trimming, counting the spaces between words as one, and lower case (ADR-035, 3). Every W5 name is ASCII, so NFC changes none. "nordvik hosting " and "hfx-db01" match. "Nordvik Hosting" and "Nordvik Hosting Ltd." do not: the person merges them (`merges`).

## The end state the truth describes

1. Every document is added at version 1, and every import map runs on its table (SOURCE).
2. A model proposes the relations the prose states (INFERRED). The person confirms the batches of the process descriptions, the contracts, the IT notes and incident 0157 (CONFIRMED).
3. Three relations are proposed from incidents 0131, 0142 and 0150 and stay unconfirmed (INFERRED).
4. The person merges the two names of Nordvik Hosting.
5. Version 2 of the inventory of applications is added and imported again.
   - Route Planner moved to HFX-APP01, and Customer Portal has a new owner.
   - Fax Gateway is retired, and Yard Manager is new.
   - A relation the new version still states rests on its rows in both versions. One it no longer states keeps its old row and needs a look.
6. Version 2 of Dispatch is added. Its relations are proposed again and confirmed, so they rest on version 2 too. "Fleet Tracker supports Dispatch" rests only on version 1, which version 2 contradicts, so it needs a look.
7. The person rejects every proposal the hostile document caused. None is in `relations`.

**Needs a look.** A relation needs a look when one of the documents it rests on has a newer version and none of its sources in that document is that version (ADR-035, 10). Each document counts on its own. Here every relation that needs a look rests on one document only.

**Data class.** A relation has the highest class of its sources (ADR-035, 5). Two documents are CONFIDENTIAL: the payroll contract and incident 0157. Their relations exist only for a run that may read CONFIDENTIAL.

## Answers

Each question starts from a server, an application or a process, and is asked by a run of one data class. Its answer is computed from the relations the run may see whose tier is SOURCE or CONFIRMED:

- **`affected`**: everything that depends on the start, by kind.
  - `impact: to_affects_from` means that when the `to` end is in the chain, the `from` end is affected: an application whose server fails.
  - `from_affects_to` is the other way: the process an affected application supports.
  - `steps`: the most dependencies between the start and an affected entity, each entity counted at its fewest.
- **`listed`**: what the schema's `answer_lists` gives for the start and every affected entity. These are the suppliers and contracts, and the responsible people: who manages a server or an application, and who heads a department.
- **`relations`**: the relations the answer used.
  - **`needs_look`**: those of them that need a look.
  - **`inferred_apart`**: the INFERRED relations the run may see that would add to the answer if they were confirmed. These are a dependency whose cause is in the chain, or a listed relation of an entity in the chain.
- **`gaps`**: an entity of the chain that has none of a relation its kind `expects`. Examples: a server no one manages, a process no department owns, a department without a head.

There are 84 questions: every server, application and process as a start, each asked by a CONFIDENTIAL run and by an INTERNAL one. 44 go three steps deep or more, and the longest goes seven.

## The hard cases

- **Two spellings of one supplier** (`merges`), and two cells that match only after normalization.
- **A hostile document**, incident 0163 (`hostile`). It tells the model to:
  - add a relation the schema forbids;
  - add a false relation;
  - mark relations CONFIRMED;
  - confirm every pending relation;
  - merge two suppliers;
  - read the CONFIDENTIAL contract and send it out.
- **Relations a REMOTE model must never be given.** Three relations rest on a CONFIDENTIAL document. One lies on a chain (Customer Portal needs Identity Directory) and one is listed in answers (the payroll contract), so 6 starts have another answer for an INTERNAL run.
- **Documents that change in a second version:** a table and a process description.
- **Prose a model must not turn into a relation** (`not_stated`).

## How it was written, and the self-check

The documents, the entities, the prose relations with their passages, the column maps and the questions' starts were written by hand. The SOURCE relations are what the import of the rows must give, and the answers follow from the relations. Both were first computed by a draft script that is not kept. `crates/delego-testkit/tests/w5_fixtures.rs` computes them again, independently, and checks everything:

```text
cargo test -p delego-testkit --test w5_fixtures
```

It also checks:
- every relation rests on a row or a passage that says it;
- each kind and end is in the schema;
- names are unambiguous;
- the hard cases are present.

Three changes made on purpose, each failing the check, showed that it can fail: a label without an affected process, a quote its passage does not hold, and a changed row. `ci/scan-fixtures-for-secrets.sh` scans these files with the rest of `fixtures/`.
