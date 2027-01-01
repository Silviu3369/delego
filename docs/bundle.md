# Checking a task's proof (run bundle)

A **run bundle** is one task's proof, exported from Delego (M7 T7.10; architecture.md §15.1; gate Q21). It holds:

- the task's events;
- its plan run's events, when the task was a step of a plan;
- the content still kept;
- the outputs its write receipts name;
- a manifest with the head of each event chain.

Anyone can check a bundle without Delego, its database or its data folder, in either of two ways:

- **With `delego-verify.exe`.** It is installed beside Delego, and `ci/package.sh` also leaves a copy beside the installer. Run `delego-verify.exe <bundle folder>`. It prints "The bundle verifies." and a summary, and exits with 0. Otherwise it prints the first thing that does not verify and exits with 1. What it prints from the bundle shows control characters and invisible formatting characters as `\u{..}`: a manifest can send nothing to the terminal, nor pass a word that only looks like another. A usage error exits with 2. It reads only the folder: no database, no data folder, no network. Its code is `crates/delego-bundle`. It shares the chain's hashing with Delego's ledger (`delego_domain::chain`), so the two cannot disagree.
- **By hand**, with any SHA-256 tool and any RFC 8785 (JSON Canonicalization Scheme) implementation, following the procedure below.

## Making one

**In the desktop.** Open a finished task's page and choose **Export proof…**. Before you choose, the card says that the proof holds the task's content in clear, at the task's data class. Windows then asks for a folder, which must be outside Delego's data folder; the dialog's title names the task's data class again. Delego writes a new folder inside it, `delego-proof-<UTC time>-<the run id's first 8>`, and never removes it. A second proof of the task in the same second gets `-2`, up to `-9`; none is ever written over another.

**With `ctl`.**

- `ctl run export <run> <folder>`: writes the same bundle. `ctl` prints the data class on stderr before it asks Core.
- `ctl events verify <run> --head <bundle>`: checks the bundle first, then that Delego's database still holds the head the bundle recorded. That is how events cut off in the database are revealed (below).

**What Core does while exporting.** Core reads the run in one read transaction. It holds the content store, so that retention and start-up reconciliation wait. It writes the bundle into `.partial-<name>`, checks it whole with the verifier's own code, and only then renames it. A bundle that would not verify, or that cannot be renamed, is removed and nothing is reported as written. The export is recorded as `run.exported` on the workspace's stream: which run, which bundle, its heads and its folder. A bundle whose export cannot be recorded is removed too, and the export refused, so an export that fails leaves no proof that Delego's record does not name. Only if Delego stops between the rename and the record (the computer goes off) does a bundle stay unrecorded; it still verifies, since the record is not part of it. Core's refusals never name a folder; the window sees none.

## What is in a bundle

```text
delego-proof-20261209T100000Z-0190a000/
  manifest.json              written last; a folder without it was cut off
  run/events.jsonl           the task's events, one JSON object per line, in seq order
  run/payloads/<seq>.json    the payload event <seq> carried, byte for byte as stored
  plan/events.jsonl          only for a plan step: the plan run's events
  plan/payloads/<seq>.json
  artifacts/<sha256>         each output its write receipts name, by the SHA-256 of its bytes
```

**A document a run read is not in its bundle** (Silviu, 1 Jan 2027), whatever its format: the receipts of the tools that read it hold the passages the run was given. Beside a passage of a PDF, Word or Excel file stands its place, such as "page 3", and with the document the SHA-256 of the original file (`read_from`). Whoever has the file can check that it is the same one and find the place (M10 T10.7).

### Event lines

**Each line of `events.jsonl`** has exactly these fields:

- `gseq`: the global order. It is not hashed.
- `id`, `stream_id`, `seq`, `kind`, `schema_version`.
- `causation_id`, `correlation_id`: a string or `null`.
- `payload_hash`: lowercase hex or `null`.
- `prev_hash`, `hash`: lowercase hex.
- `created_at`: milliseconds since 1970, UTC.

### Payloads

**What a payload is.** A payload is what the event recorded: a model's answer and its usage, a tool's arguments and receipt, a note, a question and its answer.

**Payloads that are not in a bundle.** Two kinds of payload are left out. The manifest lists each one, by `seq`, and says why:

- **Deleted under retention** (T7.9): `"why": "DELETED"`, with `deleted_at_ms` and `rule_days`. Only the payloads retention deletes can be: in the run's stream, those of `operation.succeeded` (what a model or a tool answered), `run.waiting` (the agent's question) and `run.input_provided` (the person's answer); in the plan run's stream, those of `plan.note_posted`. An output's write receipt is kept (Silviu, 10 Dec 2026): the receipt of an `artifact.write` operation that names the output exactly as Delego records it. It holds nothing the output does not keep. A bundle that says one was deleted does not verify (step 7).
- **Another step's part** (Silviu, 9 and 10 Dec 2026): in a plan step's bundle, the notes other steps of the plan posted (`plan.note_posted`) and the moves other steps made (`plan.moved`, which may hold their model's words). These are `"why": "LEFT_OUT"`, with the reason. The plan run's other events are all there, with their content.

In both cases the event, and the `payload_hash` the chain covers, stay.

### The manifest

`manifest.json` holds:

- `format`: `delego-run-bundle/1`.
- `about`, `bundle_id`, `exported_at_ms`, `delego_version`.
- `run`: `run_id`, `status`, `data_class`.
- `streams`: the run's stream first, then the plan run's for a plan step. Each has `folder`, `stream_id`, `head` (`seq`, `hash`) and `absent_payloads`.
- `artifacts`: each with `artifact_id`, `version`, `path`, `media_type`, `sha256`, `bytes` and `file`: the outputs the run's write receipts name, once each. An output recorded as the task's whose write its chain does not record (a write cut off before its receipt) is not in the bundle, which proves only what the chain records.

## The procedure

Work through the steps in this order. The first step that fails is what you report.

1. **The manifest.**
   - `format` must be `delego-run-bundle/1`.
   - `streams` must be `run`, or `run` then `plan`.
   - The `run` stream's `stream_id` must be `run.run_id`.

2. **Each stream's chain.** Read `<folder>/events.jsonl`, keep `prev` and the last `gseq`, and work line by line. Set `prev` to the stream's **genesis hash**: SHA-256 of the UTF-8 bytes of the RFC 8785 form of

   ```json
   {"d":"delego.event.genesis.v1","stream_id":"<stream_id>"}
   ```

   For each line `i` (counting from 1):

   1. **Stream.** `stream_id` is the stream's.
   2. **Order.**
      - `seq` is `i`. Otherwise an event was deleted, inserted or moved.
      - `gseq` is larger than the line before's. Otherwise events were moved.
   3. **Link.** `prev_hash` is `prev`. Otherwise an event before it was changed, deleted, inserted or moved.
   4. **The event's hash.** `hash` is the SHA-256 of the UTF-8 bytes of the RFC 8785 form of this document. Otherwise the event was changed. The document is built from the line:

      ```json
      {"causation_id":…,"correlation_id":…,"created_at":…,"d":"delego.event.v1","id":…,"kind":…,
       "payload_hash":…,"prev_hash":…,"schema_version":…,"seq":…,"stream_id":…}
      ```

      - The values come from the line, with `gseq` and `hash` left out.
      - Hashes are lowercase hex strings, and integers are JSON numbers.
      - RFC 8785 sorts the members by name and writes no spaces.
   5. Set `prev` to `hash`.

3. **The head.** The last line's `seq` and `hash` must be the manifest's `head`. Otherwise events were cut off, or added at the end.

4. **The payloads.** Check every event whose `payload_hash` is not `null`:
   - **Listed as absent** in `absent_payloads`: `<folder>/payloads/<seq>.json` must not exist, and the event must be one whose payload may be absent for the reason given (above). A `DELETED` entry needs `deleted_at_ms`, no earlier than the event's `created_at`, and `rule_days` of at least 1; a `LEFT_OUT` entry, a `reason`, and only in the plan run's stream.
   - **Not listed:** the file must exist, and its SHA-256 must be `payload_hash`.

   Every entry of `absent_payloads` must name an event that carries a payload.

5. **A plan step's plan stream.** It must hold, in the bundle, the payload of an event that starts this task, naming it as `run_id`: `plan.step_started`, `plan.item_started`, `plan.step_retried`, `plan.step_reworked`, `plan.item_reworked` or `plan.coordinator_again`; or `plan.items_retried`, one of whose `items` names it.

6. **The run against its chain.**
   - **Its status.** `run.status` must be the status the last of the run's **status events** leaves it in. `run.created`, `run.requeued` and `run.input_provided` leave it `QUEUED`; `run.active`, `ACTIVE`; `run.waiting`, `WAITING`; `run.succeeded`, `run.failed`, `run.cancelled` and `run.expired`, `SUCCEEDED`, `FAILED`, `CANCELLED` and `EXPIRED`. Every change of a run's status appends one of these events, so the last one is the run's status. A stream with none does not verify.
   - **Its data class.** `run.data_class` must be `PUBLIC`, `INTERNAL`, `CONFIDENTIAL` or `SECRET`, in that order, and no lower than the `data_class` of any `context.manifest` payload in the run's stream: the class of what the run's model was given.

7. **The outputs.** An output's **write receipt** is the payload of an `operation.succeeded` event of the run's stream whose `receipt` is an object with exactly `artifact_id` (not empty), `path` (not empty), `version` (at least 1), `media_type`, `sha256` (64 lowercase hex digits) and `bytes`. Two write receipts that name one output differently do not verify. For each entry of `artifacts`:
   - **Its file.** `file` is `artifacts/<sha256>`. Its bytes' SHA-256 is `sha256`, and its size is `bytes`.
   - **Its receipt.** A write receipt names its `artifact_id` with this same `sha256`, `path`, `version`, `media_type` and `bytes`, and no other entry names the same output.

   And every output a write receipt names is in `artifacts`.

   **No write receipt deleted.** A result (`operation.succeeded`) is of the operation the attempt before it names: the last `operation.dispatching`, `attempt.started` or `operation.unknown` before it, by its payload's `operation_id`, since a run carries one operation at a time. When that operation's `operation.proposed` names the tool `artifact.write`, the result is a write receipt, which retention keeps, so `absent_payloads` must not list it as deleted.

   So the list of outputs is the chain's: none can be added, replaced or taken out, nor taken out with its receipt said deleted.

8. **Nothing else.** The folder holds no file other than:
   - the manifest;
   - the events files;
   - the payloads in the bundle;
   - the artifacts.

## What a bundle proves, and what it does not

The chain is tamper-evident, not tamper-proof (ADR-024).

**What a bundle proves.**

- **The record is intact.** A bundle that verifies has every event, in order, unchanged since it was exported. Every payload and every output in it is the one the events recorded.
- **The database still holds it.** `ctl events verify <run> --head <bundle>` checks that the database still holds the head the bundle recorded. Deleting a stream's newest events leaves a valid, shorter chain that the chain alone cannot see. A head kept outside the database reveals it: "the chain ends at seq N: its newest events were cut off".

**What a bundle does not prove.**

- **Not who exported it.** Someone who rewrites a bundle whole, recomputing every hash, can make it verify. A bundle shows that it is consistent, not who made it. Keep a copy, or its manifest's `head`, somewhere the person checking trusts.
- **Not that an absent payload was deleted.** The manifest's list of absent payloads is not covered by the chain. A bundle that verifies shows which payloads it lacks, that each is one Delego's retention deletes or another step's part, and that their hashes are still recorded. It does not prove that Delego deleted them under its rule, nor when.
- **Not that a plan step's plan stream is there.** A run's own chain does not name the plan run it was a step of. A plan step's bundle with its `plan/` folder and the manifest's plan stream taken out verifies as the bundle of a task on its own. Whoever checks a plan step's proof must know from elsewhere that it is one; `delego-verify` names the plan run's stream when the bundle holds it.
- **Not the run's exact class.** The task's data class is not in its chain. A bundle that verifies shows a class no lower than any context the run's model was given; a higher class says more than the chain, never less.

## Bundles and retention

A bundle exported before a retention sweep keeps everything it held. It still verifies after the sweep, and `events verify --head` against it still passes, because a sweep deletes payloads but never events.

A bundle exported after the sweep holds fewer payloads. It lists each deleted one with its tombstone's time and rule, and its chain and head are the same as before. Its outputs are all still tied to the chain, since retention keeps their write receipts.

## The data class and where a bundle goes

A bundle holds the task's content in clear, at the task's data class. Anyone who can open its folder can read it. Delego writes a bundle only into a new folder inside a folder the person chose: a full path to an existing folder, outside Delego's data folder. The desktop's window never sees that path, only the bundle folder's own name.
