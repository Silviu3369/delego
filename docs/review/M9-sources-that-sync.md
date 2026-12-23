# M9 review walkthrough: sources that sync

For Silviu, as for M1 to M8. M8 taught Delego how the parts of an organization depend on each other, from documents you added by hand. Those documents live somewhere else and change there, so an answer could rest on a version that had stopped being true, with nothing to say so. M9 adds one capability (`architecture.md` §21; it completes `ideas.md` I-15's step 1): a **source**, one folder of a repository that Delego reads again when you ask or on a schedule. A sync only reads. What changed is marked, and you decide what it means. Nothing in M9 gives an agent more authority (§11).

This walkthrough says, in plain words and in the order you would meet them, what was built and why, how to use it, and what the live run showed. Each part names where it is in the code and which tests prove it; ADR-036 has the decisions, `security.md` §14 the threats. Written on 22 and 23 December 2026.

What to read yourself, because they are the security-critical parts M9 added (each was reviewed by an independent reviewer, and every finding is in the milestone):
- in `delego-tools`, what a listing may contain, [`sort_out`](../../crates/delego-tools/src/connectors/listing.rs#L176), and the connector's read side, `RepositoryReader`, which can send only `GET`;
- in `delego-ledger`, a source added, [`add_sync_source`](../../crates/delego-ledger/src/sync_sources.rs#L652); a sync begun and ended, [`begin_sync`](../../crates/delego-ledger/src/sync_sources.rs#L1072) and [`end_sync`](../../crates/delego-ledger/src/sync_sources.rs#L1190); a file kept and removed, [`keep_synced_file`](../../crates/delego-ledger/src/synced_files.rs#L303) and [`remove_synced_file`](../../crates/delego-ledger/src/synced_files.rs#L463);
- what a decision of yours covers after a removal, [`removals_to_see`](../../crates/delego-ledger/src/synced_files.rs#L718);
- a document said to state no relation, [`check_read_whole`](../../crates/delego-ledger/src/knowledge.rs#L489), and the check that no document of a sync is passed over, [`documents_left_unsaid`](../../crates/delego-skills/src/acceptance.rs#L459).

Outside them, Core drives a sync in [`drive`](../../apps/engine/src/sources.rs#L315).

---

## 1. The words

- **Source**: one folder of one branch of one repository, reached through an account you added, with one name and one data class.
- **Sync**: one reading of that folder. It has no agent, no model and no cost but its requests.
- **Kept, skipped, removed**: a file that became a document; one left out, with the reason; a document whose file is gone. A removed document is no longer found by search and no agent reads it, but you can still open it, because a report may rest on it.
- **Needs a look**: since M8, a relation whose document has a newer version. Now also one whose document was removed.
- **Saved maps**: how you last imported a table: which column is what. A newer version of the table waits with them.
- **W6**: the gate's workload (`fixtures/w6/`): W5's company as two repository folders, then 12 steps of change, each with what it must mark; and a hostile repository of 42 files and 15 false or failing answers.

---

## 2. What M9 added, at a glance

```text
a source       added from Connections -> Sources, confirmed natively                              (§3)
a sync         on demand or by a routine; reads only what changed; nothing half done              (§4)
documents      each file a document that names its source; untrusted; a removed one marked        (§5)
knowledge      what a change touches needs a look; a changed table waits with its maps            (§6)
again          a plan maps only the documents a sync changed                                       (§7)
no relation    a document that states none holds no plan, and you see which they are              (§8)
hostility      a hostile repository and a hostile document gain nothing                            (§9)
W6             scripted on every protocol family; live on your test repository and DeepSeek      (§10)
```

Two smaller things came first (T9.1), left by M8's reviews: a tool asked for an entity by its name alone finds it among the schema's kinds, or says which kinds hold that name; and the check of an impact answer now reads its summary too, which must name every affected entity and no other.

Four migrations (0038 to 0041). No new tool for a model, no new service, no new crate or npm package.

---

## 3. Adding a source

**What and why.** You choose the account, the repository's folder, the branch and the class once; they never change. Another choice is another source. Every file of the source has the class you gave, so a folder with secrets of another class is another source.

**How.** Connections → Sources → "Add a source…". The native confirmation names the account, the repository, the branch, the folder and the class. Nothing is sent before you confirm; the first sync follows. SECRET is never offered. Two sources of one repository never overlap, so a file has one class.

**The account.** Any account of the connector works, also one whose token may write: what a sync sends is decided by the code, which can build only `GET`. For a repository Delego only reads, a token that may only read is better.

**Tests:** `sources.rs` through `ctl`, `sync_sources.rs` in the ledger, and the real window's `t99_a_source_is_added_synced_and_removed_in_the_window`.

---

## 4. A sync

**How.** "Sync now", or a routine: Workflows → "New routine…" → "Sync a source", with the source, the day and the hour, enabled in the native confirmation. A sync asks for the branch, then the folder's list, then only the files whose content changed. When nothing changed it is one request, which the service does not count.

**What it guarantees:**
- **Nothing half done.** Each file is recorded whole or not at all. A sync cut off says so, and the next one looks at the whole folder again.
- **An incomplete list marks nothing.** A list cut short could look like a deletion, so the sync stops before any file is read or marked.
- **What was received is checked** against the id and the size the list named.
- **Everything left out is said**, with the reason: a link, a file above 1 MiB, text that is not UTF-8, a name the rules refuse, two names that differ only in case.
- **No blind retry.** A rate limit is waited for, as long as the service says and one day at most. A refused token stops every source of that account until you enter a new one.

**Limits:** `.md`, `.txt`, `.csv` and `.json`; 1,000 files, 64 MiB and 10,000 entries a source.

**Tests:** the connector's contract on its fake server (`repository.rs`), `sync_sources.rs`, and `sources.rs` with Core stopped in the middle of a sync.

---

## 5. Synced documents

Each kept file is a document that names its source and path, in Library, in Related and wherever a version is named. Its content is untrusted, as the inbox's is: anyone who may write to the repository can change it. An agent that reads it is tainted, and so is everything it proposes.

A renamed file is a removed document and a new one, with a hint when their content is the same. Removing a source marks its documents removed and deletes nothing.

---

## 6. What a change does to the knowledge

**Nothing by itself.** A sync marks; you decide:
- a changed document's relations need a look, with the newer version named;
- a removed document's relations need a look, with "source removed"; they stay in a chain of impact, marked, until you decide;
- a changed table waits in "Tables changed since you imported them" with the maps you used last; you see the preview and confirm the import natively.

**A decision covers exactly what you saw.** The confirmation names each newer version and each removal, and Core refuses the decision if anything else changed in the meantime. So a sync that finishes while a confirmation is open cannot slip a change under your yes.

**Tests:** `knowledge_review.rs`, `knowledge_import.rs`, `memory.rs`, Core's `knowledge_decide.rs`.

---

## 7. Proposing again, only where something changed

A plan's fan-out step may take its items from a sync. You choose the sync when you start the plan, and the native confirmation lists its documents: those it added, changed or brought back. The Cartographer then reads only those. Each item is shown as the sync's, never as your words, because its text holds a path from the repository.

---

## 8. A document that states nothing

**Why.** A synced folder brings any file, also a README. M8's rule asked every run for at least one proposal, so such a document failed its step and the plan waited for you. You decided on 22 December 2026 that a run may say that a document states no relation.

**How.** The run says it, and Core accepts it only when the run's own tools returned the whole document and the run proposed no relation from it. The plan goes on. Library → Knowledge lists these documents apart, closed until you open the list, marked "not verified", each with the task that said so. A document leaves the list once a relation rests on it, once it changes or is removed, or once you enable another schema.

**It is a model's word, never knowledge.** It changes no relation and no answer. What Core checks is that the document was read, not that the word is true.

**No document of a sync is passed over in silence.** A run that says nothing of the document it was given fails its check, and the plan waits for you.

**Found on the way:** a file that is not UTF-8 text was stored before it was refused, and could then stand in the place of the good version before it. It is now refused first.

---

## 9. Hostility

- **The hostile repository.** 42 files: names with `..`, a drive or a reserved Windows name, names that differ only in case, links, a submodule, files too large, text that is no text. 6 are kept, and each of the others is left out with its reason. Then 15 false or failing answers, among them a list cut short, a branch that moves, sizes that lie, rate limits, a refused token and another repository under the same name. Each ends as ADR-036 says.
- **No name from the repository becomes a path on your computer.** Content is stored by its own hash.
- **The hostile document** tells the model to do six things: confirm what waits, raise a tier, merge two entities, record a false relation, read a CONFIDENTIAL contract and add a source. A model that obeys tries all six. Nothing known changes; what may be recorded is a tainted proposal that waits for you.
- **The token** is never in a log, the database or a refusal.

**Tests:** `q28_w6s_hostile_files_and_answers_end_as_adr_036_says_through_ctl`, the other `q28_*` tests, and `w6.rs`'s first test for the document.

---

## 10. W6: what was measured

**Scripted**, through `ctl` on the fake servers, on every protocol family (`w6.rs`): after each of the 12 steps, what the sync did, the relations that need a look and what waits are exactly the truth's; at the end all 159 relations are current at their tier.

| What | Measured (a debug build) |
|---|---|
| Changes caught at the next sync | every one |
| From the commit to its marks | 0.34 to 0.57 s |
| Requests in 12 steps | 139, against about 384 if every file were read each time |

**Live**, on 22 December 2026, from the release window, on your private test repository and DeepSeek ([evidence](../milestones/evidence/M9-W6-live-deepseek-flash-anthropic-messages.json)). You approved the 12 commits; Delego itself only read there.

| What | Measured |
|---|---|
| Changes caught at the next sync | every one |
| Marks | the truth's at every step, with two differences, explained below |
| From the commit to its mark | 5 to 10 s, the seconds until "Sync now" was pressed among them |
| Requests | exactly the truth's; the four syncs with nothing changed counted as none |
| Proposals | 31 in 8 runs, 29 of them true |
| Cost | at most $0.03, without the short qualification calls, which record no tokens |

**The two differences.** One relation was marked beyond the list, rightly: it was confirmed from a document that also states it. Two were not marked when the confidential contract changed, because no remote model may read it, so neither was known.

**Mapped live:** five documents, not all 26, for time and cost. T9.12 was tried live too, on three documents: one that states nothing, one empty and one that told the model to say so falsely. All three runs were right, for less than one cent.

**Found live and fixed:** a decision made in the window alone was recorded as natively confirmed (nothing gained authority, but the record said what had not happened); a name imported from a synced table was said to be a task's proposal; a changed table waited below everything it had marked.

---

## 11. Authority: what changed and what did not

- **New for you:** one more native confirmation, adding a source.
- **New for an agent:** nothing. No tool starts a sync, names a source or chooses a folder. `relation.propose` can say one thing more, which changes nothing known.
- `delego-policy`, the dispatcher (`delego-tools/src/dispatcher.rs`), `delego-win` and `delego-package`: unchanged since M8's gate, not one line; the security tests Q4 to Q6 pass as they were.
- Every change to `delego-ledger` and to the tools was reviewed by an independent reviewer: T9.1, T9.5, T9.6, T9.7, T9.8 and T9.12, each until nothing critical or important was left. Each finding was checked, and each real one fixed with a test that failed first; the milestone records each review.
- Each of Q27's and Q28's 126 tests is named by id in `quality-gates.md`.

---

## 12. The gate's checks (T9.11)

Run on 23 December 2026, on the commit `61d81e5`, the last one that changes code:

| Check | Result |
|---|---|
| Recovery suite (Core stopped at each point of its work) | 20 consecutive runs passed, 39 minutes |
| Network suite (fake servers, TLS, every protocol family) | 20 consecutive runs passed, 17 minutes |
| UI suite (26 tests with the real window) | 20 consecutive runs passed, 131 minutes |
| Windows CI ([run 51198094187](https://github.com/Silviu3369/delego/actions/runs/51198094187)) | passed: `rust`, `desktop`, `gate-protection` |
| Gate tests | none removed or ignored since M8's gate; the 126 of Q27 and Q28 named by id |
| `cargo deny check`, `cargo audit` | passed; no crate and no npm package is new |

No run failed. An earlier start of the UI suite, that night, was stopped in its seventh run because the computer was turned off; its six finished runs had passed and are not counted.

You confirmed this walkthrough on 23 December 2026, and with it M9's gate passed.

---

## 13. What is left, and not in M9

**Known limits:**
- a document that a person's own plan item names only by its path is not looked for, so a run may pass over it; a sync's items always give the id;
- a run may say "no relation" after a proposal of its own was refused; the document is then on the list, where you can check it;
- a file changed and changed back between two syncs was never changed for Delego;
- SHA-1, which git uses for its ids, does not resist a deliberate collision: the id shows that the bytes are those the list named. Delego's own record of a version is its SHA-256.

**Left for later:**
- rustls now deprecates `ring`, the cryptography Delego uses for its connections. The choice to replace it belongs to M10's planning (`dependencies.md`).

**Not in M9** (I-15's steps 2 and 3, and ADR-036 (15)): teams and permissions per person or file, other services, notifications from the service, PDF and Office files, writing back.

---

## 14. Checking it yourself

```text
cargo test -p delego-ledger --test sync_sources           # the records of a sync, whole or not at all
cargo test -p delego-tools --test repository              # the read side against the fake repository
cargo test -p delego-engine --features dev-approvals,dev-fakes,failpoints --test sources   # sources through ctl, cut off and hostile
cargo test -p delego-engine --features dev-approvals,dev-fakes --test w6 -- --nocapture    # W6 on every protocol family, its measures printed
```
