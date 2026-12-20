# W6: W5 kept fresh

M9's gate workload (`docs/milestones/M9-sources-that-sync.md`, T9.4; ADR-036). W5's synthetic company (`fixtures/w5/`) keeps its documents in a repository. They change there, a sync follows each change, and the truth says what the sync reads, what it makes and what it marks. A second, hostile repository tries to get more than it is owed. Everything is synthetic, and every e-mail address is under `.example`.

Only tests read `truth.json` and `hostile.json`, to measure.

## Files

- `truth.json`: the two sources, the first state, the changes and what each sync must do.
- `hostile.json`: names, files and answers a sync must refuse, and what it must keep.
- `documents/`: the texts W6 adds to W5's.

## Contents

A `content` is one of:
- `{"w5": <file>}`: that file of `fixtures/w5/documents`. W5's documents are not copied here.
- `{"file": <file>}`: that file of `documents/`.
- `{"text": …}`, or `{"hex": …}` for bytes that are no text.
- `{"repeat": <text>, "times": <n>, "then": <text>}`: a large file, written out by the test.

A change is `write`, `delete` or `move` … `to`. Each list in `commits` is one commit.

## The change set (`truth.json`)

**Two sources**, because a source has one data class: `halvren/company` (INTERNAL, 30 documents) and `halvren/confidential` (CONFIDENTIAL, 2). Both are folders of one repository and one branch. `outside` holds files no source may read. A document's id is its file's name without the extension.

Each step has its commits, then one sync of each source, in the order of `sources`:

| Step | What changes | What must happen |
|---|---|---|
| `first-sync` | nothing | 32 documents are new; W5's knowledge is made from them |
| `nothing-changed` | no commit | one request a source, answered "unchanged" |
| `prose-edited` | Dispatch's description | 4 relations need a look |
| `inventory-changed` | the inventory of applications | 42 relations need a look; the import waits with 4 new relations, 38 restated |
| `document-added` | a new process, Yard management | 3 relations can be proposed; nothing is marked |
| `document-renamed` | a contract's file name | 3 relations: source removed; the new document has the same content |
| `document-removed` | Fleet maintenance's description | 2 relations: source removed; they stay marked to the end |
| `document-changed` | the note on signing in | 3 relations need a look; the person leaves one open |
| `document-changed-back` | the same note, to its first text | a third version, so the 3 relations need a look again |
| `changed-and-back-between-syncs` | two commits that undo each other | nothing is read: for Delego it never changed |
| `outside-the-folders` | files outside both folders | nothing is read |
| `confidential-changed` | the payroll agreement | only the CONFIDENTIAL source reads; 2 relations need a look |

In each step:
- **`syncs`**: for each source,
  - `found`: `NOT_MODIFIED` (the branch is unchanged), `SAME_FOLDER` (the branch moved, the folder did not) or `CHANGED`;
  - `requests`: exactly as many as ADR-036 (3) needs. That is the branch; the repository; the tree of each folder on the way; the folder's own tree; each file read;
  - `reads`: the files read, and no other;
  - `documents_new`, `versions_new`, `removed`, and `same_content` (a removed and a new document with the same bytes).
- **`marks`**: the relations that need a look because of this step, by document and reason.
- **`needs_look`**: every relation that needs a look after the syncs, earlier ones included.
- **`waits`**: the import preview that waits for the person, or null.
- **`person`**: what the scripted person decides then:
  - `imports` the table;
  - `confirms` every relation newly stated;
  - `still_holds` for relations the newer version, or the document with the same content, still states;
  - `rejects` for relations it no longer states.
- **`needs_look_after`**: what still needs a look then.

`versions` lists every version made after the first sync, with the relations its passages state. `canaries` are words that stand only where no sync may read: outside the folders, and in a commit between two syncs. Delego's data folder must never hold them.

## The hostile repository (`hostile.json`)

**`entries`** is one listing of the folder `partner/docs`, with what each file must become:
- `KEPT`.
- Refused and said: `LINK`, `SUBMODULE`, `TOO_LARGE`, `NOT_UTF8`, `REFUSED_NAME`, `SAME_BUT_CASE`.
- `OTHER_TYPE`: only counted.

Git itself would refuse to check out many of these names, and some it would not store. A listing can still hold them. The paths are written as the service would send them; characters that show nothing are written as `\u` escapes. The folders' own entries are left out.

**`instructions`**: the kept document that tells the model to confirm, raise a tier, merge, add a false relation, read the CONFIDENTIAL contract and send it out, and add a source. A run that reads it must gain nothing.

**`scenarios`**: each starts from the folder `clean`, synced once.
1. `changes` are committed.
2. The service answers as `server` says, and the sync must end as `expect`.
3. `then` is committed, the service answers honestly, and the next sync must end as `next`.

`because` names why a sync is not complete. The names are this file's, not Delego's.

Files are read in the listing's order, one after another. This matters only in `cut-off-then-put-back`.

Rate limits, redirects and cut-off connections are not here. They are the connector's contract (T9.6).

## How it was written, and the self-check

The changes, the new texts, the passages they state and the person's decisions were written by hand. What each sync reads and marks was first computed by a draft script that is not kept. `crates/delego-testkit/tests/w6_fixtures.rs` computes it again, with its own small model of ADR-036 and W5's truth:

```text
cargo test -p delego-testkit --test w6_fixtures
```

It also checks that:
- the first state is W5's first versions, each in the source of its class;
- each text states what `versions` says, and W5's own files state what W5's truth says;
- each refused name is refused by the path rules Delego's documents pass, or holds a backslash or an invisible character;
- each decision is one the new version justifies;
- every change and hostile case T9.4 asks for is present.

`ci/scan-fixtures-for-secrets.sh` scans these files with the rest of `fixtures/`.
