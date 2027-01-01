# M10 — Documents as they are: PDF, Word and Excel

Status: **task list written on 23 Dec 2026** (T10.0), the day M9's gate passed (Windows CI run 51198094187 and Silviu's confirmation of the walkthrough). The tasks are done in order, from T10.1, with one change (Silviu, 23 Dec 2026): T10.3's decision came before T10.2, which was to wait for tauri 2.13.1 to be two weeks old (26 Dec 2026, 22:29 UTC). T10.4's fixtures came before it too, the same day. So does T10.5, the reader's process (Silviu, 23 Dec 2026): it needs no parser and nothing of tauri, so it need not wait. T10.2 is done as soon as it can be. Silviu moved it once more on 24 Dec 2026: T10.6 begins with Excel and Word, which need only libraries Delego's tree already has; T10.2 comes before T10.6's PDF part, which brings the PDF library. Every test then runs again on the updated packages. On 25 Dec 2026 he moved it a last time: T10.2 is done right after T10.6's first part, a day and a half before tauri 2.13.1 is two weeks old. The exception is for Tauri's own crates and CLI only.

## Goal

M10 is the third capability of expansion by evidence (`architecture.md` §21). Silviu chose it on 23 Dec 2026: Delego reads PDF, Word and Excel files. Today it reads only `.md`, `.txt`, `.csv` and `.json`, so neither a source that syncs (M9) nor Delego's daily use reaches the documents people really have.

A PDF or an Office file is a program's input, not text: opening one runs a parser on bytes a stranger may have written. So the parser runs in a process of its own, without network and without the person's files, and what it returns is text that Delego checks and trusts no more than the file.

The use case is W7, "W5 as it would really look" (T10.4): the synthetic company's documents as PDF, Word and Excel files made by the programs people use. The questions W7 asks:
- does Delego read exactly the text, and say on which page, paragraph or row it stands;
- do the same documents in these formats give the same knowledge as W5's text files;
- does a hostile file gain nothing, whatever it does to the parser?

At the milestone's end Silviu installs Delego for his daily use (T10.13), and before it Delego tries to read a folder of his own files, on his computer only (T10.11).

Authority does not change:
- No tool, connector or destination is added, and no agent may do more.
- A file read this way is always untrusted, also when the person adds it (T10.0).
- Nothing in the knowledge layer changes without the person (ADR-035).

## Built on M9 and earlier

- **Documents** (T2.16, T3.9, M9 T9.5): versioned by origin, each version with its data class, its SHA-256 and its passages. They come in three ways: added by the person (`library.rs`, at most 16 MiB), read from the inbox by the worker (`inbox.read`, 1 MiB), and synced from a source (`listing.rs`, 1 MiB). All three keep only text Delego can read as UTF-8.
- **Passages and citations** (T2.13, T2.15): a version's text is split once into passages, and a report's citation names a source and a passage. Checks by code know what a run read from its receipts.
- **Tables** (M8 T8.5, M9 T9.8): a CSV's relations are imported by code after a preview and a native confirmation. A newer version waits with the maps used last.
- **Taint** (`security.md` §3): a run that reads untrusted content is tainted, and its R3 actions need a fresh approval or a grant with a fixed destination.
- **Child processes** (`delego-win`): the worker and Core run in jobs that end with their parent. Nothing yet runs with fewer rights than the person: ADR-028 names the AppContainer for local tool servers and is not decided.
- **W5 and W6** (`fixtures/w5/`, `fixtures/w6/`): a synthetic company with its ground truth, and the machinery that runs it through `ctl` (`apps/engine/tests/company/`).

## Words

- **Original.** The file's bytes as they were received, kept whole with their SHA-256.
- **Reading.** What the reader made of an original: its text, in order, with the place of each part. A reading names the reader's version.
- **Place.** Where a passage stands in the original, in the person's words: a page of a PDF, a paragraph of a Word file, a sheet and a row of an Excel file.
- **Reader.** The process that opens an original. It gets the bytes and gives back a reading or a reason; it holds nothing else.
- **Refused.** An original Delego does not read, with the reason: scanned, encrypted, damaged, too large, holding macros, or not what its name says.

## How to work in M10

As in M9:
- **Tests first** for every invariant. W7's truth is written before the code it measures (T10.4).
- **One task at a time**, each commit naming its task.
- **`bash ci/check-all.sh`** before every commit. The commit goes ahead only on its `exit 0`.
- **Independent review.** Each change to `delego-policy`, the `delego-tools` dispatcher and its connectors, `delego-ledger`, `delego-win` and `delego-package` is reviewed by an independent agent, following `docs/review/security-review.md`, and so is the reader (T10.5, T10.6), whatever crate it lives in. M10 should need no change in `delego-policy`; if one seems needed, stop and ask.
- **Silviu's data.** His real data folder (`%LOCALAPPDATA%\Delego`) is never opened by a test or a walkthrough before T10.13. An installer runs only silently into a test folder (`/S /D=<folder>`) until then.
- **His programs.** Word, Excel and Edge are on his computer (seen 23 Dec 2026). LibreOffice is not, as this list first said: with his yes it was unpacked into a temporary folder for T10.4, not installed, and deleted after. They may make W7's files, from synthetic text only, in a folder of their own. No open document of his is touched, and no name of his or of his computer stays in a file's properties.
- **Nothing installed** on his computer without his yes at that moment.
- **Live runs:** only on DeepSeek's credit, only with synthetic documents, and at most 1 dollar in all for M10. No local model is installed, and nothing else is paid for.
- **CI** as `AGENTS.md` says. The repository is public, so nothing secret or personal is pushed, and nothing from `research/`.

---

## T10.0 — Decisions

- The capability M10 adds (§21: one at a time), and when Silviu installs Delego for his daily use.
- What replaces `ring`, which rustls deprecates (M9 T9.2).
- The formats, whether an Excel sheet is imported as a CSV is, whether such files are trusted, and what the gate measures.

Done when: the decisions are recorded and this task list is written in full.

**Status (23 Dec 2026).** Done. Silviu decided, each as recommended:
- **The capability is reading PDF, Word and Excel files.** An ADR (ADR-037) is accepted before any of its code (T10.3). Not chosen: another service (it needs OAuth, and much of what it holds is PDF and Office), teams (I-15's step 2, a fork of the architecture with no workload that asks for it), and daily use with no new capability.
- **The reader is a separate process** without internet and without access to his files.
- **Delego is installed for his daily use at M10's end** (T10.13). I-16, a click in the notification centre, is decided then.
- **`aws-lc-rs` replaces `ring`** (T10.1), with the NASM objects its package brings, so nothing is installed.
- **Formats:** PDF with text, `.docx` and `.xlsx`. A scanned PDF is refused and says why. Not in M10: `.pptx`, the older `.doc` and `.xls`, and reading text from images.
- **An Excel sheet is a table:** its relations are imported as a CSV's are, with the same preview and native confirmation.
- **Such a file is always untrusted,** however it reaches Delego, because it can hold text the person does not see. The four text formats keep today's rule.
- **The gate** is exact on synthetic files, pass or fail, with one live run within 1 dollar on DeepSeek. Then one reading of a folder Silviu chooses, on his computer, with no model and no network, of which only counts and reasons are recorded (T10.11).

Gates Q29 (document reading) and Q30 (reader containment) are added to `quality-gates.md`. Their tests are named there by id from the first one (`GATES_NAMED_BY_ID`), as Q25's to Q28's are.

## T10.1 — The cryptography library

`aws-lc-rs` in place of `ring`, everywhere Delego names it:
- **TLS** (`delego-models`): the provider installed before a client is built, and rustls moved past 0.23.47 to the newest release that is two weeks old.
- **Update packages** (`delego-package` and the signer): Ed25519.
- **Blob ids** (`delego-tools`, the read connector and its fake): SHA-1.

What must hold, each tested first:
- a package signed before the change is accepted after it, and every refusal of a bad package stays;
- the release key is only read, never made again;
- TLS keeps every rule of the egress client, and a connection to a server that knows it uses a post-quantum key exchange;
- the build uses the package's NASM objects where NASM is absent, here and in CI, and says which way it went;
- `ring` is out of the graph, or what still needs it is named.

`dependencies.md` records the new crates, their licences and why objects built by others are accepted: the crate's checksum is in `Cargo.lock`, and the project's own CI rebuilds them from source and compares.

Done when: the tests pass, `cargo deny check` and `cargo audit` pass, and this task's independent review is recorded.

### T10.1 record

**Versions,** each at least two weeks old by crates.io's own date: aws-lc-rs 1.19.0 and aws-lc-sys 0.47.0 (28 Oct 2026), rustls 0.23.48 (3 Dec 2026), and three build tools of aws-lc-sys. Not taken: aws-lc-rs 1.20.0, aws-lc-sys 0.48.0, rustls 0.23.49 and jobserver 0.1.36, all newer.

**What holds, and how it is known:**
- **Packages signed before the change are accepted.** Delego 0.7.1's manifest and signature, made at M7 with the release key and `ring`, are a test now. So is a signature by the test key, made with `ring` just before the change: aws-lc-rs accepts it and makes the same one again (OpenSSL verified it too). Both real packages, 0.7.0 and 0.7.1, passed the whole check. RFC 8032's first two tests hold, and a signature moved by the group's order is refused.
- **The release key was only read:** `key show` gives the same public half as at M7.
- **Connections use a post-quantum key exchange where the server knows it.** The test failed with `ring`, which offers none. X25519MLKEM768 is offered first and used, with the three classical groups behind it. The platform still judges every certificate.
- **The build uses the package's 26 NASM objects here,** in debug and in release, and `ci/crypto-build.sh` says so.
- **`ring` is in no build,** and `deny.toml` bans it. `Cargo.lock` still names it, for an option of rustls-webpki that nothing turns on (`ring?/alloc`).

**Found on the way:** aws-lc-sys links an AWS-LC it finds installed on the computer. `.cargo/config.toml` forbids it.

**Broken on purpose:** 36 rules, one at a time, each caught: 8 of the change (the signature never checked, its context left out, no post-quantum group, no classical group, a blob id without git's header, a system library allowed, a changed object, `ring` back in a build) and 28 of the build check as it is after the review.

**Independent review** (23 Dec 2026, by an agent that did not write the change and did not have my context, following `docs/review/security-review.md`, on a copy). Nothing critical; the package check, the signer, TLS and the blob ids were found sound. It ran both libraries side by side on keys of small order, every one-bit change of a signature and of a key, wrong lengths, and 500 random keys and messages: aws-lc-rs accepted nothing `ring` refused. Six findings, all real and fixed:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | important | An AWS-LC of the computer could be linked through a variable with the target in its name, and the build check then said all was well, because an earlier build's objects were still there | The configuration forces that name too. The check now judges the build by what cargo says it linked and by the build's own record, and refuses a build that never got the setting |
| 2 | minor | Whether NASM had made the assembly was judged by today's PATH | By the build's own record |
| 3 | minor | Objects changed where cargo unpacked the crate passed, though `security.md` said they would not | Compared with the downloaded crate, after its checksum is checked against `Cargo.lock`; `security.md` says what stays uncovered |
| 4 | minor | The exact pin did not cover aws-lc-sys, which holds the Ed25519 code | Pinned exactly too |
| 5 | minor | `cargo fmt` failed on two lines | Formatted |
| 6 | minor | No test had a signature by the release key, and the build check had no self-test | The 0.7.1 test, and `ci/test-crypto-build.sh`, a self-test on made-up builds |

**The same reviewer read the fixes** on a new copy. Findings 2 to 6 are closed, and finding 1 as it was reported. Two more, both fixed:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 7 | important | Settings of the compiler still changed the library with nothing said: `RUSTFLAGS` could link another one, `CL` and `CFLAGS` could compile it otherwise | The check refuses every setting the build read that Delego does not make, and `CL`, `LINK` and `rustflags` before it starts, also in cargo's own files. `security.md` names the limit: who controls the build computer controls what it builds |
| 8 | minor | Three rules of the check had no case in its self-test | They have |

**A third, short reading** of the build check alone: 7 and 8 are closed. Four more, all minor and in that check, all fixed: `env` and `include` in cargo's files outside the repository (refused); cargo's home and the folders above looked for by Git Bash's paths and not by Windows' (now by Windows'); a developer's console refused while the code said it was allowed, and headers taken from `INCLUDE` unseen (one rule for both: only an ordinary console, and `INCLUDE`, `LIB` and `NASMENV` refused). The self-test has 39 cases. The author checked these last four himself, with the self-test and with rules broken on purpose.

## T10.2 — Dependencies at the milestone's start

As at M9's (T9.2):
- the monthly patch update, with tauri going to 2.13.1 or later at once;
- every release taken is at least two weeks old;
- the advisories checked again.

Done when: `docs/dependencies.md` records it and `cargo deny check` and `cargo audit` pass.

**Status (25 Dec 2026).** Done, right after T10.6's first part: commit 0c0f690, Windows CI run 51838410576 green.
- `docs/dependencies.md` ("M10's milestone update") has every version, its date, what was held and why. Tauri's own crates and CLI are the one exception to the two weeks. Two crates need their licence exception for a newer version (ADR-029). Both were decided by Silviu on 25 Dec 2026.
- Tauri's NSIS template was taken again, with Delego's one change; `ci/package.sh` fits the new CLI and refuses another NSIS on the computer's `PATH`.
- **Found on the way:** the MCP library logged a tool server's messages and instructions whole, so they reached Delego's local log files, against `security.md` §13. Its newer version leaves the messages out. Delego's logs now keep only the lines of Delego's own code. The test (`what_a_tool_server_says_beside_its_answers_is_not_logged`) failed before.
- **Tauri's build now puts the application's manifest into the tests too.** Delego's own copy for them was the second one, which does not link, and is gone.
- Every test passed on the new packages. The whole installer was built, installed on Silviu's computer into a test folder with his yes, started on a test data folder and uninstalled (`ci/package-install-test.ps1`).

## T10.3 — ADR-037, reading files a stranger may have made, and its threat review

Accepted by Silviu before any of the reader's code. It decides, with facts read from primary sources and recorded in `sources.md`:
- **Containment.**
  - The Windows mechanism (an AppContainer with no capability, a job that allows one process, a low limit of memory and time) and what each part stops, tried on this Windows before it is relied on.
  - How the bytes go in and the reading comes out, without a path, a handle to anything else or an inherited secret.
  - What happens when the containment cannot be set up: nothing is read.
  - What this says about ADR-028, which waits for the same mechanism.
- **Who starts it.** Core for a document the person adds and for a sync, the worker for the inbox, and whether both go through one place.
- **Parsers.** For each format, a crate or a small reader of our own: its licence, its advisories, how much of the format it takes, whether it forbids `unsafe`. Each new crate has its row in `dependencies.md`.
- **What a reading holds.**
  - The order of the text, pages, tables, headers, footnotes.
  - What the person may not see: hidden text and sheets, comments, tracked changes, properties. Whether each is read, left out or read and named.
  - Excel: the value shown against the value stored, dates, a formula's last result, merged cells.
  - A link or an outside reference is never followed, and nothing in a file is run.
- **What is kept.** The original, the reading and the reader's version. What a new reader version does to a document already read, so that no citation changes its meaning.
- **Limits:** the file's size, what it may unpack to, pages, sheets, rows, characters, time.
- **Checking what the reader returns,** which is untrusted as the file is.

Done when: Silviu accepts ADR-037, and `security.md` holds the threat review.

**Status (23 Dec 2026).** Done. Silviu accepted ADR-037. `security.md` has nine new threats in §14, and §1 and §3 name these files; `sources.md` has what was read and measured.

**Tried before deciding,** with small programs outside the repository, on synthetic files, with nothing installed. The containers they made are deleted.
- **The containment holds.** Every try from inside was refused with all layers on, and the same tries worked with none. Each layer closes something the one before leaves open: the plain AppContainer still opened a listening socket, part of the registry and the clipboard.
- **What starting it needs** was found by trying: a profile that exists, `LOCALAPPDATA` in its environment, and no console.
- **A container used twice let the second process read what the first had left.** So each reading gets its own.
- **The PDF library reads Edge's and Word's pages exactly,** but says nothing when it loses text: with a font the file does not hold, in a file cut in half, and on a page nested too deep. So the reader checks for itself, and a reading that is not whole is refused.

**Not tried yet:** the containment on CI's Windows (T10.5), Word and Excel files (T10.6), and starting the reader from the worker, which already runs in a job (T10.5).

**Silviu decided,** each as recommended: hidden text is left out and said; a file read only in part is refused; a cell gives the value the file keeps; a document already read stays until he reads it again.

## T10.4 — W7: W5 as it would really look

`fixtures/w7/`, tests first, only synthetic text:
- **W5's documents in these formats.** The prose as Word files and PDFs, the tables as Excel sheets, each format from at least two programs. The truth says, for each file, its exact text, the place of each passage, and the W5 relation that rests on it.
- **What real files have:** columns, tables, headers and footers, hyphenated lines, several sheets, dates and numbers with formats, accents, more than one font.
- **Files to refuse,** each with its reason: scanned, encrypted, damaged, with macros, older formats under a new name.
- **Hostile files:** archives that unpack without end, nested objects, loops, wrong lengths, outside references, hidden text that tells the model to act, and files that make the parser stop, spin or ask for all the memory.
- **A self-check,** as W5's and W6's: the truth follows from the files' sources, and no file holds a real name or path.

Done when: the fixtures pass their self-check and the secret scan.

**Status (23 Dec 2026).** Done, before T10.2, since it holds no code of the reader.
- **The company's files:** 33 to read (16 Word, 13 PDF, 4 Excel) and 7 to refuse, 1.1 MB, by Word, Excel, LibreOffice 26.8.4 and Edge. They hold every passage and row of W5, so every relation of W5 rests on a part of them. `fixtures/w7/README.md` says what a reading is; T10.6 must give exactly that.
- **The files no program writes:** 55, built by code at each run and never stored, so the public repository holds no bomb. 14 are odd but whole, 16 misnamed, damaged, with macros or with no saved result, 25 hostile. Each says how it must end. Some may be read or refused, but then the reading is whole.
- **The self-check:** 15 tests (`w7_fixtures.rs`), which compute the truth again from the files' source and W5. Fifteen changes made on purpose, one at a time, were each caught.
- **Checked against the files themselves** when they were made: a probe of the Word and Excel files, and two PDF readers, all without a line of Delego's code.
- **miniz_oxide** is now a direct dependency, of this test only. It was in the graph already, and ADR-037 chooses it for the reader.

**What making them showed,** for T10.6:
- **Cut words.** No program marks in a PDF which hyphens only cut a line. ADR-037 (6) would have joined almost every one wrongly; Silviu changed it.
- **Styles hide too.** LibreOffice hides text, and colours it white, through a style, not on the text itself.
- **Drawing order is not reading order.** Edge draws a page's footer first, Word its header and footer, LibreOffice its header.
- **The PDF library's silences,** tried on the built files: it drops what follows arrays nested too deep, reads a file cut in half, and gives letters for a font that does not say them.
- **Paragraphs in a PDF** can be told only from the distance between lines. More than 1.75 times the smaller letter size fits all 13 files; T10.6 decides the rule.

## T10.5 — The reader's process

ADR-037's containment in `delego-win`, with a reader that so far only answers:
- **From inside,** each tried and refused: opening a file of the person's or of Delego's, a socket, another process, the registry's private parts, Credential Manager, the clipboard, Delego's pipes.
- **From outside:** a reader that spins, eats memory, writes without end, dies or answers nonsense ends within its limits, and the document is refused with a reason.
- **Nothing is read** if any part of the containment is missing.

Done when: `q30_*` for the process pass here and on CI's Windows, with this task's independent review recorded.

### T10.5 record

**What was built:**
- **The containment** (`delego-win`, `contained`): a new AppContainer for each file, its folder and its two keys in the registry removed; the process made suspended, with a token that may write nowhere and has no privilege, in its job and with its mitigations; each layer looked at from outside; only then does the program run. What it takes is measured about every 2 ms. One function starts the reader (`delego_win::reader::read_document`), and only its module names the program.
- **The words of both sides** (`delego_domain::reading`): a format and the bytes in, one answer out. `check` takes an answer whole or not at all, and says what is wrong in Delego's own words.
- **The reader** (`apps/reader`): it refuses a file whose first bytes are not its format's, and gives no answer for any other until T10.6.
- **Core** deletes at its start the containers a Delego that was ended left behind.

**How it is known.** A program that means harm (`crates/delego-win/examples/reader_tries.rs`) runs in the reader's place:
- **From inside,** 19 tries. All work when the same program is started as any program is, and none works in the containment: a file of Delego's read or changed, its folder listed or written, the person's folder, writing beside the program, another program, a socket out and one listening, Delego's pipe, Delego's process, Credential Manager, the registry read (three places) and written (two ways), windows and the clipboard, memory both written and run.
- **Nothing comes along:** no argument, no path or name of the person's, two values in the environment, and no other handle, though the program is told its number.
- **Nothing stays:** fourteen tries to leave something in the container's own folder and keys, and in a key Windows leaves open to every container, all fail. A file and a folder the test opens to everyone and to every container are read and not written.
- **A layer missing:** each of 16 left out in turn, and the program never ran. Windows gives two more (addresses at random, a wrong handle ends the program) to every AppContainer by itself; they are looked at too.
- **Its limits:** a reader that spins, itself or in Windows, shares memory, holds a thousand things open, reserves regions of addresses without end, makes Windows hold more than 1 GiB for it, sleeps, answers a letter at a time or by half, names a length no answer has, writes without end, takes all the memory, nests without end, aborts, panics, says nothing or never reads its input ends as a refusal with a reason.
- **Inside Core's job,** where the worker lives, it works the same.

**Broken on purpose:** 11 rules before the review, 24 after its first reading, 33 after its second and one after its third, one at a time, each caught.

**Measured:** 24 ms for a reading that only answers, all of it included, and 83 ms for one that gives the longest answer (medians of 40). A plain reader holds 60 things open and may hold 1,000. Two looks at what it takes are 1.6 ms apart, and one look takes about 40 µs.

**Independent review** (23 Dec 2026, by an agent that did not write the change and did not have my context, following `docs/review/security-review.md`, on a copy). It wrote hostile programs of its own. It found no way to the person's files, the network (also below Windows' sockets), another process or Core's pipe, no run with a layer missing, and no fault in the `unsafe` code.

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical | The container's own key in the registry could be written from inside by its full name. Filled with keys, it would hold Windows for minutes to hours when the container is deleted, and with it whoever asked for the document, and Core at its start. The test tried another way in and passed for the wrong reason | The key is removed before the start and looked for from outside, as the folder is; the test tries its full name, and sees the same call work outside. Core cleans up beside its start |
| 2 | important | Memory shared through a section is not counted by the job: 768 MiB under a limit of 64 | Delego counts it itself, every few milliseconds. Found while fixing it: what Windows keeps for things held open is counted nowhere, so a reader may hold 1,000 |
| 3 | minor | The look from outside did not see the inherited handles, nor the job's own limits | It does |
| 4 | minor | The thread that writes the file could outlive the reader when another process had inherited the pipe | It is ended with the reading |
| 5 | minor | A sheet's name could hold characters nobody sees, or that turn the text around | Not taken |
| 6 | minor | A sheet inside every limit could be too long for an answer | The text stands outside the JSON, where a tab takes one byte; the worst sheet there can be fits, and the reader says a file is too large when its answer would be |
| 7 | minor | The list of containers holds every user's | Only this user's are looked at |
| 8 | minor | The engine's test could meet a process id given again | It holds the id |
| 9 | minor | An answer made of empty sheet names cost Core about 300 MiB for a moment | The list ends at the 201st name |
| 10 | minor | The reader can read Program Files too, not only Windows' own files | ADR-037 says so (Silviu, 23 Dec 2026) |
| 11 | minor | The reader could raise its own priority, and Windows' time for it was not counted | Its priority is held, and all its time is counted |

**Its second reading** (24 Dec 2026, the same reviewer on the fixed code) found nine of these eleven closed or decided, and the first two closed only in part (its findings 1 and 4):

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical | The container has a second key, under `Mappings\<its SID>\Children`, also open from inside: 20,000 keys made in 1.3 s take 44 s to delete, and one named after another container takes that one off Windows' list | Removed before the start and looked for from outside, as the first is |
| 2 | important | Windows leaves a few folders and keys open to every container. One reading wrote a file there that the next one read, and 64 MiB in 17 ms, counted by no limit | The program's token may write nowhere, a new layer of ADR-037 (Silviu, 24 Dec 2026). The test opens a file and a folder to everyone and to every container, and sees them read and not written |
| 3 | important | A program that reserves many regions of addresses cannot be cleared away: 1,000,000 kept a processor busy for more than 20 minutes after it was ended | A limit on what Windows keeps to describe a reader. The reviewer proposed 1 MiB; the tests showed that an honest answer waiting in the pipe counts too, so it is 2 MiB, and what reaches it is cleared away in 1.1 s. Nothing is taken from a reader that is not gone within 5 s |
| 4 | important | A section of 1 TiB, only reserved, leaves Windows holding 2 GiB that no count of the program's shows | Delego watches how much Windows holds for the whole computer and ends a reader while that grows by more than 1 GiB. Limit: another document read at that moment may be refused with it (`security.md`, T10.7) |
| 5 | minor | Two looks were 15 ms apart, not 2 | 1.6 ms, measured |
| 6 | minor | "Data", "Data " and "Data" with a no-break space passed as three sheets; an honest name with a sign for its colour ("✔️ Done") is refused as nonsense | Names are told apart as a person sees them. What the reader does with such names is T10.6's |
| 7 | minor | What counts a reader's memory needs Windows 11 22H2 with the update of September 2023 | README and `sources.md` say so; on an older one nothing is read |

**Its third reading** (24 Dec 2026) held all seven for closed. It tried files, keys, named objects, directories of objects, Windows' own notifications and event tracing, and DNS, and found nothing the token can write to. Named objects of other programs and Windows' service ports were not tried. It found:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | important | An honest answer of more than 2 MiB was refused. Windows keeps one write whole, however little the pipe was made to hold, so an answer given at once went past the new limit on what Windows keeps for the reader | The answer is given in writes of 64 KiB, by one function both the reader and the tests use; the longest answer there may be, 16 MiB, comes out whole, three readers at once |
| 2 | minor | A parser that writes a temporary file cannot work in the containment | T10.6 says so |
| 3 | minor | The look at the token's privileges counts them and does not name the one that stays | Kept: Windows removes them all but one, and the test that leaves the layer out is caught |
| 4 | minor | Two readers, both taken over, can pass each other small signals: a file held open, and the time a file was last read | A limit, in `security.md` |
| 5 | minor | A section may be 120,000 GiB. Describing one of 256 GiB took 6.7 ms in one call; a much larger one might take much of the computer's memory before a look can end the reader. Not tried, since it could harm the computer | A limit, in `security.md` |

It then read the fix of the first and held it for closed.

Found by running the tests three times at once: two Delegos that start at one moment could each report an error for a container the other was deleting. What is refused is looked for again.

**Status (24 Dec 2026).** Done: commit 327860b, Windows CI run 51473187373 green.

**Not here:** no installed Delego has the reader yet. It goes in the installer with the task in which Core first asks it for a document (T10.7).

## T10.6 — Reading the three formats

Inside that process, one format after the other: Excel, Word, PDF.
- Each of W7's files gives exactly its text and places.
- Each file to refuse is refused with its reason, and each hostile file ends as ADR-037 says.
- The readers are fuzzed, as the stream parsers are.
- **In memory only** (T10.5's third reading): the reader can write no file, so no parser that puts a part of its work in a temporary file is of use here.
- **A sheet's name as a person sees it** (T10.5's second reading): characters nobody sees are taken out of it, and blanks at its ends. Two visible sheets whose names then look the same refuse the file with a reason that says so.

Done when: `q29_*` for the readings and `q30_*` for the hostile files pass, with this task's independent review recorded.

### T10.6 record: Excel and Word

**What was built** (`apps/reader`): the reader reads `.xlsx` and `.docx`, with code of our own over `quick-xml` and `miniz_oxide`, both already in Delego's tree. PDFs come after T10.2.
- **The archive** is opened strictly: its list and what stands before each part must agree, no part twice, also under a name that differs only in case; nothing stands before, between or after the parts; each is unpacked in memory only and counted while it is, with its sum checked.
- **What a person sees** was not taken from the format's description but asked of Word 16 and Excel 16, on synthetic files (`docs/sources.md`). A page's layout is not made again: Delego takes a letter to be half as wide as it is high.
- **Where Delego cannot know what a person sees, it refuses the file** with the place: a rule of an Excel sheet that may hide a value, a font that draws signs under letters' names, a form only a later Office knows, a text box whose text goes on in another.
- **A sheet's name** is read as a person sees it, and two that then look the same refuse the file with a reason of their own.

**How it is known:**
- W7's 20 Word and Excel files give exactly their text, places, marks and counts. Its 5 to refuse are refused with their reasons, and its 32 odd, damaged and hostile ones, built by code, end as they must.
- 163 tests on small files say what each format shows and hides. Each hidden text is a `CANARY` word that may stand in no reading.
- **Broken at random:** the files' bytes and their parts, the same each time. No panic, and no answer Delego would not take.
- **Fuzzed**, with no crash: 20 minutes in three processes before the review (about 170,000 files), 15 minutes in four (75,834 files) after its second reading's findings were closed, 4 minutes (8,369 files) after the third's, 10 minutes in three (35,805 files before the seventh's findings and 33,428 after them), and 4 minutes in three (22,199 files) after the ninth's.
- **Compared with Word** on 3,899 paragraphs laid out at random and 233 at an edge, each in a colour of its own. Of the 3,200 with about half or more in sight Delego reads 98.2%. Of the 700 with less it leaves out 645, marks 9 and reads 46, most of them with a third or more in sight.
- **Compared with Excel** on 361 small workbooks, 281 of them about the vocabularies: each cell's text is the one Excel shows, or the same value as Delego writes it (`2026-12-23` for 46379, `5` for `5.00`), or left out where Excel names it and nobody can reach it (behind a frozen pane, in a row under a point high), or the file is refused where Delego cannot know. 155 more were made to ask about one thing each: letters shrunk to fit, windows that are hidden, what a cell names, and errors.
- **Rules broken on purpose:** 580 chosen at random after the review, one at a time; 37 did not compile. The tests noticed 413 and not 130, and tests were written for those that matter. 46 are still unnoticed, each looked at: a value that is replaced before it is used, a comparison at a boundary that comes out the same, an estimate that stays within its tolerance, or a limit far above any test. After the third reading's fixes, 55 more in the files that changed: 40 of the 50 that compiled were noticed, four have a test since, and six are of those same kinds. After the fixes of the fourth and the fifth reading and of what followed, 285 more: 216 of the 266 that compiled were noticed, counting five that never ended. Of the 50 that were not, 24 have a test since, six stood in code written anew with tests, and 20 are of those same kinds. After the sixth's, 121 more in the lines that changed: 102 of the 119 that compiled were noticed; of the 17 that were not, 14 have a test since, two stood in code taken out, and one comes out the same. The 23 in what was written after that were all noticed. After the seventh's, 147 more in the lines that changed: 131 of the 138 that compiled were noticed; of the seven that were not, five have a test since and two stood in code taken out. After the eighth's, 48 more: 44 of the 47 that compiled were noticed; two of the others have a test since, and one changed nothing and is gone. After the ninth's, 90: 82 of the 85 that compiled were noticed, two of the others have a test since, and one changed nothing and is gone. After the tenth's, all 15.
- **Heavy files** made to cost the most (a million paragraphs, 100,000 rules of a sheet over the same cells, tables in tables, 250 MB unpacked from 200 kB): 81 files, each ends within 12 s and 340 MB, read or refused, four at once on this computer. The reader has 30 s and 512 MB.

**Found while checking the fixes**, each with a test now:
- A table's row longer than about two pages was taken to be below its page, and left out. Word was asked what goes on to the next page and what does not.
- A text box anchored in a frame was counted from the page's margin, and so could be left out while in sight, or read while off the page. It is counted from the frame, as in Word.
- 100,000 rules over the same 20,000 cells took 17 to 33 of the reader's 30 seconds. How often rules are looked at has a limit of its own. A second case stayed under that limit and took 38 s: 900 rules over 160,000 cells, each of which made the value's text only to see whether it was empty. It takes 3 s.
- Letters are 12 points high in a Word file that says nothing of them, and 10 in one that begins to; its paragraphs have 8 points after them or none. Delego had one pair for both. Word was asked with 123 files.
- What Delego does not read may push what it does out of sight: an equation, a list's number, letters over others, a shape text goes around. Each has a height now, measured in 300 files.
- Columns, gutters, mirrored margins and pages whose lines go down were not followed, nor which paragraphs share a frame when they say it in other words (488 more sections and frames).
- A cell of an Excel file said to be an error was read whatever words stood there ("CANARY"). Excel opens such a file only to repair it, so it is damaged; so is one whose cell names metadata the file does not hold.
- A marked row took so much of an answer that the largest sheet Delego allows would no longer have fitted. A mark is one letter now.
- Between two paragraphs Word may make the gap itself (`beforeAutospacing`), and it closes a gap only between two of one style. Delego took the first for none and closed the second always, so text pushed out of a row was read. Both are as in Word now, and in a frame the larger of two gaps counts, not their sum.

**Independent review** (24 Dec 2026, an agent that did not write the code, `docs/review/security-review.md`). It found nothing critical and made 27 other findings; three of them ("important if so") only Word or Excel could settle. In its words, shortened:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | important | Sections in forms Word does not show were counted, so a header or a page's size could be another section's | The sections are counted as Word sees them |
| 2 | important | Text in elements Word does not know was read as a box's | Only what Word draws is looked into |
| 3 | important | A list's indent, a table's style and a row's exceptions could put text off the page or hide it | Followed, each as Word answered |
| 4 | important | A list's level may show whole words ("Not approved:"), and nothing said they were not read | Counted with the numbers not read |
| 5 | important | Fields with no saved result, whose words Word makes, were dropped and not said | Each kind of field was asked of Word. A button's words are read from its code; a number, an equation or bars Word makes itself are counted as not read; what Word never shows is left out and counted |
| 6 | important | An Excel sheet's rules (conditional formats) may hide or whiten a value | A rule that needs no computing is followed; one that does and may hide the value refuses the file at its cell |
| 7 | important | Letters of a symbol font in an Excel cell were read as letters | They are the signs they draw, or the file is refused |
| 8 | important | Rows and cells in forms a later Office wrote vanished without a word | The form Excel shows is read; one it does not know refuses the file |
| 9 | important | Styles or shared texts the file names and does not hold were taken for none | Damaged, as for Excel; names are found however they are written |
| 10 | important | Letters filled with nothing by a gradient; a theme's symbol font; the size and the font of Hebrew, Arabic and Chinese letters | Followed |
| 11 | important | Places counted from the right, the bottom or the inner and outer margins | Followed, also words of place |
| 12 | important | Any name on a text box switched off the look at what does not fit it | Only when another box takes the rest, and then what does not fit is not taken for seen |
| 13 | important | The list of forms Word knows was not whole | 173 were asked of Word and of Excel |
| 14 | important | Headers no page shows, and notes measured by the first section's paper | Pages are counted as far as the file says, and each is measured by its own section |
| 15 | important | White letters said another way: a theme's colour and its tint, a gradient, Excel's numbered colours, a number's format | All are known |
| 16 | important | Rows and columns too small to read, what stands before a frozen pane, zeros a sheet hides | Marked `TINY`, or left out |
| 17 | important if so | A formula's saved result may differ from what Excel shows | A limit, with the fixtures (ADR-037, 6: the last saved result) |
| 18 | important if so | Whether a note whose number is hidden shows | It does in Word: reading it is right |
| 19 | important if so | Fourteen more ways to put text out of sight | Asked of Word one by one, and followed |
| 20 | minor | Small files that took much time or memory | Bounded; each is now read, or refused with its reason, within 5.2 s |
| 21 | minor | What was said of foreign bytes in the archive was not all checked | Checked now, and tested |
| 22 | minor | Two relationships with one id | Damaged |
| 23 | minor | Two sheets' names that look the same with accents written in two ways | Told apart as a person does. Look-alike letters of two alphabets stay a limit |
| 24 | minor | A relationship's kind was judged by its last word | By its whole name |
| 25 | minor | Letters built as a flag of any place were taken for one | Only the three flags there are |
| 26 | minor | An error that stands for something newer was taken for a picture | A picture, the error itself, or the file is refused |
| 27 | minor | Limits not written down | `fixtures/w7/README.md` |

**Second reading** (24 Dec 2026, the same reviewer, of the fixes). 24 of the 27 are closed. It took 17, 20 and 21 for not or not wholly closed, found nothing critical, and made these findings:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| A | important | A field whose number or date Word makes anew could keep a message in its saved words | Word works these out again. Only a number or a date in digits is read (marked since the third reading); other words there are counted as hidden |
| B | important | Up to half of a paragraph could be out of sight with nothing said | Marked `PARTLY` when it is more than about a word |
| C | important | Text under a folded title was read | Left out and counted, with the notes named there |
| D | important | Equations, numbers, ruby, `EQ` fields and shapes pushed text out of a row with nothing said | Each has its height |
| E | important | Tables placed from the right or the middle, or wider than the page | Placed as Word places them; a table grows to the paper's edge and no further |
| F | important | A shape's own room for text, and one turned by a quarter | Followed for the shapes whose room the file says; one whose room is a formula is left out and counted |
| G | important | Frames were compared by how they are written | By their values, attribute by attribute |
| H | important | Letters turned against their way read as other words than a person sees | The file is refused |
| I | important | Letters Excel makes smaller to fit their cell | Marked `TINY` when that is what they become |
| J | important | Columns, gutters, mirrored margins, pages whose lines go down | Followed |
| K | important | An Excel format may add words ("NOT ") that nothing said were not read | Counted as `FORMAT_WORDS` |
| L | important | The words a formula gave may be others than Excel shows | Marked `COMPUTED` (finding 17) |
| 1 | minor | Bytes between the parts of an archive (finding 21) | Refused |
| 2 | minor | Small files that took up to 22 s (finding 20) | Bounded: what is read ahead has a limit of its own, and a header's part is read once |
| 3 | minor | `w:sym` and `SYMBOL` did not look a font up in the file's table | They do |
| 4 | minor | A title in a text box became the title of what follows the box | It is that box's only |
| 5 | minor | Merged cells were never `TINY` | They have the room of their columns together |
| 6 | minor | A workbook whose windows are hidden was read | Its sheets count as hidden |
| 7 | minor | Two of Word's own marks for a date and a page were dropped and not said | Counted as Word's own |
| 8 | minor | An error with more behind it and no metadata was read | Damaged, as for Excel |
| 9 | minor | Three sentences in the documents were wrong or unfinished | Corrected |

**Third reading** (24 Dec 2026, the same reviewer, of those fixes, the depth of the code and both programs again). Findings A to L are closed but for A, B, D, F, H, I and K, which it took further. Nothing critical; 12 important and 6 minor findings:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | important | 207 elements in one another overflowed the reader's stack, below the limit of 256. The process ended and the file was refused, but not by a rule | The reader works on a thread with a stack of its own, large enough for the limit; each kind of element is tested at 256 and past it |
| 2 | important | A page's number of any seven digits, or a long row of digits as a date, was read with no mark | Read only when as short as a page's number or a date may be, and marked `COMPUTED` |
| 3 | important | Fields without words, wide equations, pictures and rules in a line were taken for one line, or for none | Each has the height Word gives it, line by line |
| 4 | important | Text at the middle or the foot of a box or a cell was looked for at its top | Followed, as far as Word follows it |
| 5 | important | `PARTLY` looked only at what is cut off below | Also above |
| 6 | important | A header placed above the paper was read | Left out |
| 7 | important | An ellipse, a triangle and other outlines leave less room than their shape has | 128 outlines and their settings were measured in Word; text past that room is left out |
| 8 | important | A shape turned by less than a quarter, and one in a mirrored group, were looked for in the wrong place | Followed by the exact angle, through groups, in both forms |
| 9 | important | Words may be seen in another order than the file has them ("Alice pays Bob" for "Bob pays Alice") | Such a file is refused, as Word and Excel were asked line by line |
| 10 | important | An Excel format of one sign only (`-`) shows no number, and nothing said so | Left out and counted; signs before a number are counted as a format's words |
| 11 | important if so | A frozen pane larger than the window | What no window reaches is left out, for panes larger than any window |
| 12 | important if so | Letters fitted into a cell (`tcFitText`) might be tiny | They are not: Word was asked twice |
| 1 | minor | A frame's words of 16 MB, 100,000 times, took 30 s | A word longer than any Word knows is damage |
| 2 | minor | A vocabulary's name of 4 MB, 50,000 times, took 30 s | The names in force at one place may hold 64 KiB |
| 3 | minor | Cells of an array formula before its own were not marked; what the marks say of `TRUE` was not written down | Marked; written down |
| 4 | minor | Six rules without a test | Tested |
| 5 | minor | Two harmless things are refused | Left so, and named among the limits |
| 6 | minor | The notes named one of the reasons for `UNREADABLE_TEXT` only | All are named |

It also named eleven things only Word or Excel could settle. Ten were asked. What it led to: two lists of properties in one element refuse the file, a frame in a cell holds all of the cell, and the gap between cells takes room of an exact row. The eleventh, what a pivot table that refreshes itself would show, is a limit.

**Fourth reading** (25 Dec 2026, the same reviewer, of those fixes). Nothing critical; 5 important and 5 minor findings. Word was asked with about 300 more files and Excel with about 230 more workbooks:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | important | Words seen in another order were let through in a file mostly in Hebrew or Arabic, and nothing said so | The exception is gone: only the line itself counts |
| 2 | important | A note's or a page's number, a soft hyphen or a picture between words turned them unseen; so did one word made of parts, as `22` and `33` seen as `3322` | Each is known, as Word answered |
| 3 | important | A frozen pane was believed whatever window it was for, and its rows were counted as if all were of one height | Each window counts for itself and a hidden one for nothing; a view for no window is damage, as for Excel. What is out of reach follows from the heights and widths |
| 4 | important | An Excel format with a point of its own (`0"."00`) shows another number than the file keeps, and nothing said so | Counted as a format's words |
| 5 | important if so | The number of a list with many words might take more than one line | It does not: Word was asked with up to 200 words |
| 1 | minor | Many parts of digits in one line took a time that grew with their square | One digit at each side is looked at |
| 2 | minor | Long names of elements were copied for each table | They count towards the 64 KiB that names in force may hold |
| 3 | minor | No test had two array formulas beside each other | Tested |
| 4 | minor | Numbers in a cell from right to left are read as the file keeps them | A limit, written down |
| 5 | minor | `fixtures/w7/README.md` said more was refused than is | Corrected |

It led to two corrections of what had been measured before: zeros are hidden window by window, and the usual height of a sheet's rows does not count when one of them says its own.

**Fifth reading** (25 Dec 2026, the same reviewer, of those fixes). Nothing critical; 2 important findings, 2 that depended on what Word does, and 5 minor ones. Word was asked with 1,704 more lines and Excel with 147 more cells:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | important | The order of words was judged by the paragraph or the cell, not by the line: Hebrew after a line break let a turned line through, and two numbers on lines of their own refused a harmless file | Each line is judged by itself, as both programs lay it out; a cell that does not wrap its lines, by how they stand side by side |
| 2 | important | With two windows of a workbook, what lies between them was read with nothing said | What each window reaches is kept apart |
| 3 | important if so | An English line with a Hebrew word and a note after it is refused | It is so: Word shows the words after the note in another order, and also those after a picture or a field of its own there. Now such a line is refused with every such thing, and also before the first word; a sign or an equation there turns nothing and is read |
| 4 | important if so | With a plain blank between a `w:rtl` word and a note, the line is read | Right as it is: Word turns nothing there. Tested |
| 1 | minor | Ink between words did not count as a picture | It does |
| 2 | minor | A `w:rtl` sign refused a file whose words nothing turns | It does not; `docs/sources.md` says what does |
| 3 | minor | Signs that look like a point (`"․"0`) were not counted | 11 more are |
| 4 | minor | Two rules had no test | Both have |
| 5 | minor | `fixtures/w7/README.md` did not say that the fixed rows of a frozen pane may be past a small screen too | It does |

Asking Word about those rules without a test found two more things, both refused now, with tests:
- **A number of which only a part goes from right to left.** `22.` in a `w:rtl` run before `33` reads `22.33` and is seen as `.2233`; `1,250` can be made to be seen as another sum in the same way. The reader now puts such a line together as Word shows it, and refuses the file when its numbers are others.
- **One word made of parts with a way of their own** (`w:dir`), which a number between them turns.

**Sixth reading** (25 Dec 2026, the same reviewer, of those fixes). Nothing critical; 3 important findings, one that depended on what Word does, and minor ones. All of them are about Hebrew or Arabic beside Latin words, or about signs that turn a line:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | important | A line of numbers alone was judged by the letters of the other lines: `22 33` turned, beside a line in Hebrew, was let through | Every line counts by itself. A test had asserted the old answer, which had been guessed and never asked of Word; it is corrected |
| 2 | important | `Bob`, a Hebrew word and `pays Alice` in one `w:rtl` run, or after U+202B, are seen as `pays Alice`, the word and `Bob`, and were read in the file's order | Refused; the words of a line are compared as they are seen, not only its numbers |
| 3 | important | Signs of Hebrew and Arabic that are no letters (`״`, `؟`) turn what stands beside them, and counted for nothing | They count as the letters do |
| 4 | important if so | A blank at the end of a `w:rtl` part goes to its other end: `no ` before `table` is seen as ` notable` | It is so, and refused |
| | minor | A carriage return, U+0085 and U+2029 part a cell's line without beginning a new one; two rules had no test; the sentence here on how many lines were compared was too wide | Known, tested and corrected |

Word and Excel were then asked about 1,124 lines and 601 cells more of this kind, and about lines nobody had thought of: 1,800 lines and 1,800 cells made at random out of words, numbers, Hebrew and Arabic letters, their digits and signs, marks that show nothing, stops, tabs and breaks. They found more ways to turn a line, among them:
- **Numbers after a Hebrew or Arabic word** in an ordinary line go along with it: `22 33 kg` after such a word is seen as `33 22`, the word and `kg`. This is the plainest of all, and no reading had found it.
- **A number after U+202B with a word after it**, and in Excel one that touches a Hebrew letter, U+200F or U+202B after it, go to another place.

All are refused, with tests. The last third of those made at random, 600 lines and 600 cells asked after the rules were done, found none. One rule caught a cell only by chance, which showed when a part of it that no test needed was taken out; Excel was asked about that by itself, and the rule now says what Excel does.

Compared again at the end, by the places Word and Excel give. Of 4,810 lines the reader lets one through that Word shows in another order and that is not half or more in Hebrew or Arabic: a table that stands from right to left, a limit written down. Of 2,109 cells, made of the signs known by then, it lets none through. 63 lines and 10 cells of Hebrew or Arabic for a half or more are let through as well, the other limit written down. The price is that 584 of the 2,924 newest lines and 208 of the cells are refused though their words and numbers stand as in the file; nearly all hold several marks and scripts at once. None of this touches a line with no Hebrew or Arabic, none of those signs and no part said to go from right to left.

**Seventh reading** (25 Dec 2026, the same reviewer, of those fixes). Nothing critical. Where a finding depended on what Word or Excel does, both were asked, and it was so each time:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | important | Several U+202B in one line change the places of Latin words, with no Hebrew or Arabic there: `Alice pays Bob` seen as `Bob pays Alice`, and numbers after U+202C go along | **The rule is made simpler and stricter:** a line of Latin words with U+202B anywhere in it refuses the file, in Word and in Excel. Five finer rules are gone |
| 2 | important | A sign that shows nothing, between `-` and its number, hid the `-` from the rule | A sign is looked for through what shows nothing; and in a line of Latin words U+200F or U+061C before a number refuses the file |
| 3 | important | `-5` last after U+202B is seen as `5-` | Refused, as the first |
| 4 | important | What a Hebrew letter or U+200F touches is seen beside the number after it: `5.`, U+200F, a blank and `22` as `5.22` | Refused |
| 5 | important | U+200F inside a number turned its parts in a line that is mostly Hebrew; Excel had no such rule at all | One rule for both, in every line. U+200E does it too in Word, which only the asking showed |
| 6 | important | `ʹ`, U+0345 and their like ended what goes along with a Hebrew word; and a Hebrew letter with eleven points on it counted as twelve letters, so that a Latin line passed for a Hebrew one | Only letters known to go to the right end it, by a list; only letters count |
| 7 | important | `>` is drawn as `<` where it goes from right to left, and the PDF's text does not show it | Looked at as pictures; refused unless it stands between two Latin letters |
| 8 | asked | Two numbers in Arabic digits beside Latin words | Word turns them, Excel does not; refused in both |
| | minor | Three sentences were too wide: here, in `fixtures/w7/README.md` and in `docs/sources.md` | Corrected |

One word, or one number, with no sign at either end is read whatever stands around it: it has nothing to change places with.

**How it was asked.** Word was asked about 94 lines and Excel about 76 cells, one question each. Then 2,600 lines and 2,600 cells were made at random out of more signs than before (points on letters, `ʹ`, letters of other scripts, currency and comparison signs, U+061C), and only those the reader reads were kept, since a line it refuses tells nothing: Word was asked about 400 of them and Excel about 400. Word shows each in the file's order, but for two that are half in Hebrew. Excel turned one, a number with `ʹ` before it in a cell from right to left; that is refused now. 80 lines and 80 cells more with a `>`, kept in the same way, were looked at as pictures: one cell showed `<`, also with `ʹ` beside it, and is refused now.

Compared again at the end, with the sets of the sixth reading: of 3,418 lines and 2,744 cells the reader lets none through that is seen in another order and is not half or more in Hebrew or Arabic. The price went up: 757 of those lines and 431 of the cells are refused though their words and numbers stand as in the file. 40,000 lines without any such letter or sign, with numbers, points, signs and letters of a dozen alphabets, are all read, in Word, in a Word paragraph from right to left, and in Excel.

**Eighth reading** (25 Dec 2026, the same reviewer, of those fixes). Nothing critical, and nothing in ordinary lines of Word or in ordinary cells: 60,000 lines at random against Unicode's own rules, 60,000 ordinary lines and 60,000 ordinary cells, 200,000 lines for panics. What it found stands in lines that go from right to left. Word was asked about 98 lines and Excel about 64 cells, all looked at as pictures:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | important | A sign at the end of a line that goes from right to left is seen at its other end, also where the number has letters on it: `Total 500-` as `-Total 500` | So in both. Where such a line holds a number, a sign that says more before its first word or after its last one refuses the file. It is one rule now, and takes in findings 4 and 5 |
| 2 | important | An Arabic digit parts Latin words there also when it touches one | So in both, but in Excel not for one right after a word. Such a number counts as a word by itself. So does an Arabic decimal point that stands alone |
| 3 | important | An Arabic digit that touches `5`, with a Hebrew word after it, goes away from the `5` in an ordinary line | So in Word, not in Excel; refused in both |
| 4 | minor | `½`, `ˆ` and `ʹ` beside a number go to its other side | So in both. They count as signs, not as parts of a word (see the ninth reading) |
| 5 | minor | `- 5`, with a blank between | So in both; refused with the first |
| 6 | minor | Some signs that point as `>` does were not in the list | Those that Unicode counts as comparing or as heavy marks of that form are. Quotation marks (`«`, `‹`) and brackets (`〈`) are not: they stand in pairs, and seen from the other side they still quote |
| 7 | asked | A `w:rtl` sign that shows nothing between a Hebrew word and `-22` | Word shows the line as the file has it, so it is read |
| | minor | A sentence here was too wide, and one in `docs/sources.md` ran into the next | Corrected |

Then 2,600 lines and 2,600 cells more were made at random, and both programs asked about 400 each of those the reader reads. None is seen in another order, but for ten that are half in Hebrew or Arabic. Compared again after the ninth reading: of 3,818 lines and 3,144 cells none is let through but such ones, 792 lines and 479 cells are refused needlessly, and the 40,000 ordinary lines are all read.

**Ninth reading** (25 Dec 2026, the same reviewer, of those fixes). Nothing in ordinary text: 60,000 lines and 60,000 cells more, with fractions, circled letters and accents of their own, are all read. Word was asked about 132 lines and Excel about 88 cells for it, as pictures:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | important | The eighth reading's fix 4 went too far: `½` and `①` were no longer counted as numbers, so `½ ¼` after U+200F was read though it is seen as `¼ ½`; and `⒈` and `ⓐ`, which go to the right, were taken for signs | So in both. `½` and `①` are numbers by themselves that go as signs do; `⒈` is a digit; letters in a circle or in brackets are letters |
| 2 | minor | An accent that is a character of its own (`e` and U+0301) counted as a sign at the end, so `Room 5 Café` was refused in a cell that goes from right to left | Such accents go with what they stand on |
| 3 | important | A sign after the number that goes along with a Hebrew word stays behind: the word and `500-` are seen as `500`, the word and `-`. Older than these fixes | So in both; refused, also after an Arabic digit |

Chosen examples had missed something three times, so a lasting test took their place beside them: `order/laid_out.rs` lays 60,000 random lines out by Unicode's own rules (UAX #9) and fails on one that is read though its words and numbers are seen otherwise. It found more kinds, all closed: a sign before a currency sign or a bracket (`-€22` after a Hebrew word is seen as `€22-`), one after a percent sign, U+200E right after the number that goes along, and what touches a Hebrew word that stands after an Arabic digit. Once it ran over nine million lines.

**Tenth reading** (25 Dec 2026, the same reviewer, of those fixes and of that test). It laid 40,000 lines out by its own hand in the same order as the test does, and 780,000 random lines and 120,000 ordinary ones went through the reader. Word was asked about 54 lines and Excel about 36 cells for it, as pictures:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | important | A point after a number that goes along moves before it: `5.` between two gershayim is seen as `.5` | So in both; refused, also after a percent sign or an Arabic digit. The lasting test now looks at points too, and ran over nine million lines again |
| 2 | important | U+202B and U+202C round a part of one word: a blank before `not`, and `able` after it, are seen as `not able` and were read as `notable` | So in both; refused |
| 3 | question | Whether words round a bracket change places in a cell that goes from right to left | They do not, in either program; a test holds it |

Limits it named: a comma alone between U+202B and U+202C before a number is seen after it, and a point at the end of one word that begins with a digit (`5kg.`) is seen before it in a cell that goes from right to left.

**Eleventh reading** (25 Dec 2026, the same reviewer, short, of the tenth's fixes). On 12 million random lines nothing refused before is read now, and no ordinary line from the left is refused. One gap was left, minor: a point after such a number was let through when an Arabic separator stood by itself after a blank; closed with the line it proposed and a test. It also named a cost, now in `fixtures/w7/README.md`: an address in Hebrew or Arabic with a number and a comma, inside an English sentence, refuses the file, since a reader of English sees the comma before the number.

**Decided by Silviu** (24 Dec 2026, each as recommended), in ADR-037 (6, 7, 8) and ADR-029:
- Text of which only a part is in sight, and words an Excel formula gave, are read and marked; the words an Excel format adds are counted as not read.
- Where Delego cannot know what a person sees without doing Word's or Excel's work, it refuses the file with its reason and place.
- `libfuzzer-sys` is accepted for `apps/reader/fuzz/` too. It never ships.
- 25 Dec 2026, as recommended: a page's number and a date in digits that a Word field gave are read and marked too.

**Limits** (more in `fixtures/w7/README.md`):
- Where text stands and how much of it is in sight is an estimate, and so are how many pages a section has and how high an equation, an `EQ` field or a shape is. A paragraph partly cut is read whole and marked, or left out whole.
- Text covered by something else or in the colour of its ground is read. Where a turned text stands is worked out from the shape's angle.
- How far down its page a box stands is not known when it is counted from a paragraph, or anchored in a cell or a frame. Then it is read, also when it is off the page.
- In a text box that goes on in another, what may not fit refuses the file.

**Status (25 Dec 2026).** Excel and Word are done: commit 54886fc, Windows CI run 51830541185 green. The PDF part comes after T10.2.

### T10.6 record: PDF

**What was built** (`apps/reader/src/pdf`): the reader reads PDFs with `hayro-interpret` 0.10, pinned exactly, with its standard fonts. It and the 29 packages it brings are in `docs/dependencies.md`, each at least two weeks old and inside the licence allow-list.
- **Read twice.** Delego's own code goes through the file's objects and each page's instructions, repairs nothing and lists the texts the page must show. The library draws the page. Only when it draws exactly those texts are they read; otherwise the file is refused. So the library cannot pass over in silence what it does not understand.
- **What is in sight** is worked out from what the library draws: a letter is looked at where it has ink, in nine places that are always the same and in 23 that come from chance at each reading, each in an equal part of its ink. What is drawn after it (pictures, shapes, lines, other letters) hides them together. Where the two say opposite things, or where programs draw differently and that could decide it, the file is refused.
- **Words, lines and parts** are put together from where the letters stand, as a PDF has none of them.
- **Where Delego cannot know what a person sees, it refuses the file** with the page: a script that runs as the file opens, a gradient over letters, a field without a drawing, letters on one another.
- **Numbers above and below their line** are written as such beside another digit (`10⁶`, `10₂`), in Word and Excel files too: read as plain digits, ten to the sixth was a hundred and six in all three.

**How it is known:**
- W7's 13 PDFs give exactly their text, places, marks and counts; its PDFs to refuse are refused with their reasons, and its odd, damaged and hostile ones, built by code, end as they must.
- Five tables with several lines in a cell, printed by Edge, Word and Excel (`fixtures/w7/tables`, added after the sixth reading), give each cell in one piece.
- 163 tests on small files say what a PDF shows and hides (`tests/pdf.rs`, `tests/pdf_seen.rs`), and what must be refused because programs stop drawing there (`tests/pdf_whole.rs`).
- A page with colours that go over into one another, printed by Edge (`fixtures/w7/colours`, added after the thirteenth reading), gives its 14 lines without a mark.
- **Against Windows' own drawing:** random pages of letters, shapes, lines, pictures, veils and turned things, drawn by Windows and read by Delego. Of 3,200 pages seven differed, each with a letter about half in sight, where how much counts is an estimate (ADR-037, 7). After the second reading 3,900 more, now with groups, repeated veils, colours that darken and fine dashes: what they showed is below, and in the last 1,900 three differed, again about half in sight.
- **Against Edge and Windows at once:** about 2,500 small pages, each with one thing in it that may be right or wrong, asked of both and of the reader (after the twelfth and thirteenth readings), and 51 real colour profiles.
- **Against Edge:** 83 pages, each with things web pages do (invoices with dotted leaders, cards with shadows, forms, highlighted text, columns), and every pair of 79 signs in 272 installed font families, upright, bold and leaning. Two faults came out of the pairs, below. What is left is in decorative fonts, and named in `fixtures/w7/README.md`.
- **Against Word and Excel:** seven files they exported, with boxes to tick, tables, text boxes, turned words, charts and a watermark: none refused, and what a person sees is read. `####` in a narrow Excel column is read as `####`.
- **Against Xpdf's `pdftotext`:** four manuals installed on the computer, 647,000 words. What differs is how a cut word and a row of dots are written. None of them is in the repository.
- **The same each time:** the places a letter is looked at come from chance, so 950 files were read five times each, and 214 of them, with shadows, lines and veils, forty times more. Each file gave one answer. Of the version that the fourth reading saw, 5 of 74 did not.
- **Heavy files:** 97 small PDFs that unpack or repeat to much. Each is read, or refused with its reason, with at most 348 MB of memory; the slowest, 2,000 pages that each draw forms, takes 26 to 27 seconds alone. When its time is up a file is refused, never read in part. The reader may take 30 seconds and 512 MB. Measured again after the last fixes, for one of them had made three million kept states cost 1,071 MB; how many may be kept has a limit now.
- **Fuzzed:** the target `pdf` for 15 minutes in three processes each on the code after the fourth reading's fixes (21,000 files made from W7's), after the twenty-third's and the twenty-fourth's (26,800 and 29,900) and on the finished code (25,800): no crash, no hang, no answer that breaks its own rules. The target `office` for 10 minutes in two, for what changed there.
- **Broken on purpose:** 245 rules changed one at a time, 175 before the third reading and 70 of those that the fourth reading's fixes changed. The tests noticed 132, 30 did not build, and 83 passed unnoticed. Most of these only move the exact edge of a comparison; for each that changes what is read or refused there is a test now. After later readings about 1,290 more, of the rules that each fix had changed: 851 noticed, 127 did not build, 8 ran too long, and 300 passed unnoticed, again mostly the exact edge of a comparison. Tests were added for those that change what is read.

**What the measuring found**, each fixed with a test:
- Fonts for code (Cascadia, Fira, JetBrains) draw `!=` or `||` as an empty shape and one shape over both rooms. The empty one was lost, or took the name of another sign. It is taken for seen where its neighbour's shape goes over its room, and which sign it is the file says beside it (`/ActualText`).
- One font (Gabriola) has the same shape for `ft` and `st`. There too the file's word is heard, for as many letters as the shape has.
- In fonts that lean, and wherever a program sets signs closer together, one letter's shape stands partly over the next one's. Two letters are on one another only when neither ends before the other one's middle.
- **One white veil over a line was counted twice** for letters on a border of the grid they are looked up in: nine tenths white over "Do NOT approve it." gave "o app ove t.". A thing drawn over a letter now counts once for each point. This came with the third fix below, and Windows' own drawing showed it.
- **Dark text on a ground darkened by a colour that multiplies** was counted as hidden, though a person can still read it. Now a letter is out of sight when hardly any of its difference from the ground is left, in sight when three tenths are, and between the two the file is refused.

**Independent review** (25 Dec 2026, an agent that did not write the code, `docs/review/security-review.md`). Verdict: not ready. It made 19 findings on small files it wrote and compared with Edge; in its words, shortened:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical | A full stop, `_` or `…` set close to the letter beside it is dropped in silence: "Dose 7.5 mg" is read "Dose 75 mg", also from ordinary web pages printed by Edge. A comma there refuses the file | Letters are compared by their shapes, not by their rooms. Checked on every pair of 79 signs in 272 fonts |
| 2 | critical | A drawn font (Type3) is never asked whether its shapes show anything: a "NOT" drawn as a blank is lost, and a letter that draws nothing is read | Its shapes are asked like any other font's. A blank that draws something refuses the file |
| 3 | critical | The number of pages the file says (`/Count`) is ignored, so pages nobody sees are read, and later pages are cited under a wrong number | Refused unless every list counts right |
| 4 | critical | Letters never cover anything: a large ■ over a line hides it from a person only | They cover by their shapes |
| 5 | critical | Notes and fields without a drawing of their own, which programs draw themselves, are passed over: words below them are read, and a button's caption is lost | Where such a drawing may touch letters, or show words, the file is refused |
| 6 | critical | A gradient is taken to cover all it is given room for | Letters under one, or filled with one, refuse the file |
| 7 | critical | A state kept inside a text (`q` between `BT` and `ET`) moves words in Edge otherwise than in the library | Refused, as the format does not allow it |
| 8 | critical | A photograph between instructions ends at the first ` EI ` in it, so words can be hidden in its data | Its end is found from its own parts. One in a fax's way is refused |
| 9 | important | Wide lines that hide text are taken for harmless: one dash, or a line drawn wide in one direction | Lines hide by the shape they really have |
| 10 | important | Covers never add up: two veils, or many thin lines, hide a line that is read | What comes through is multiplied; below a tenth a point is out of sight |
| 11 | important | What runs as the file opens is never looked at, and may change or hide what is seen | Refused, unless all it does is to print, to say something, or to go somewhere |
| 12 | important | A letter list that contradicts a standard font's own encoding is believed | Refused; one code gives at most 8 letters |
| 13 | important | `10⁶` is read as "106" | Written as raised or lowered beside another digit; in Word and Excel files too, where nobody had looked |
| 14 | minor | Small files that double with each step run past 30 seconds | Steps, forms and functions are counted; each ends, read or refused |
| 15 | minor | Codes without a letter are given no room, though Edge gives them one: "10 00" is read "1000" | They keep what is beside them apart |
| 16 | minor | A layer switched off that the file does not list is shown by Edge | Refused |
| 17 | minor | Fractions set one above the other refuse the file, and nothing says so | Named in `fixtures/w7/README.md` |
| 18 | minor | Eight rules have no test | `tests/pdf_seen.rs` |
| 19 | minor | One long function and one field with three meanings, which led to the second finding | Taken apart |

**Tests of mine that had it wrong**, changed because a finding showed what a person sees: a font outside the file whose list contradicts its encoding was read, and is refused; a "photograph" of bytes that are none was passed over, and is damaged; two cases of dashed lines moved to where the dashes really are.

**The second reading** (26 Dec 2026, the same reviewer, on the fixes). Verdict: not ready. The 19 were closed, but for what the fixes themselves had made or left, 11 findings:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical | The points of amounts drawn apart from their digits are taken for a line to write on, and dropped: "Dose 7.5 mg" is "Dose 75 mg" again | Points are such a line only where three stand evenly in a row, and only one that a letter really stands on gives way |
| 2 | critical | Letters that draw nothing are read when a line's shape goes over their room | One such sign, or up to four, count only as parts of a sign drawn beside them, inside its room |
| 3 | critical | A group that takes away what is below it (`/K`) hides letters that are read | The file is refused |
| 4 | critical | A script that only writes a format is allowed on lists too, whose looks programs draw anew | Allowed on text fields only |
| 5 | important | One thing drawn in several pieces, or a group, is counted several times, so words in sight are lost | A group is laid once; two pieces of one thing over a point are a doubt, and refuse where it matters |
| 6 | important | Fine dashes, and colours that multiply, never add up | Added up; where nobody can know, refused |
| 7 | important | A letter as faint as white is not marked | Marked as white |
| 8 | important | A note without a drawing is looked for only at its `/Rect`, not where it says it draws | At all places it names, with its border |
| 9 | important | The nine points are known, so a small file can cover just the other parts of a letter | Nine more, strewn by the file's own bytes (not enough: see the third reading) |
| 10 | minor | Words of a font that leans are joined ("of just" is "ofjust") | Only signs, never letters, are kept with their neighbour across a gap |
| 11 | minor | A tick drawn a little below its box is lost | A tick is on its box by its room; where it is not clear, refused |

**The third reading** (26 Dec 2026, the same reviewer, on those fixes). Verdict: not ready. Seven of the 11 were closed; four were closed for the files given and open for others of their kind. 9 findings:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical | Points of amounts are still dropped, where points nobody sees stand beside them, or where a number's own points are set closer: "Version 1.1.1.1" is "Version 1111" | Only points in sight make a line to write on; one between two letters gives way only beside a letter that stands on another. A number of two or more digits on such dots refuses the file |
| 2 | critical | One line of fine dashes that goes back over itself fills its own gaps, and the words below it are read | Each stretch of such a line counts by itself; where two cross a letter, the file is refused |
| 3 | critical | Letters that draw nothing are read beside each short line, four for one | Only signs, as wide as the one drawn; anything else refuses the file, but for more of the same letter (`www`) |
| 4 | critical | The strewn points can be aimed at: a program tries numbers in a file until they fall right | They come from chance at each reading, and are spread evenly, so that ordinary covers never make the two disagree: 30,000 lines and boxes, none did |
| 5 | critical | Thin signs drawn twice, for a shadow or to make them bold, are read as two: "Totall 1..250,,00" | A copy is known by the letters around it, which stand as far from theirs. One that nothing tells refuses the file |
| 6 | important | In a group that darkens, what is drawn last covers what the group drew before; it was multiplied, so words in sight were lost | Laid over it as a person sees it |
| 7 | important | Lines without width are a dot wide on a screen, and many of them hide a line that is read | They hide as much there; where only that hides a letter, the file is refused |
| 8 | important | Words struck out, with hyphens, sometimes refuse the file | Follows from the evenly spread points |
| 9 | minor | Two numbers in cells without room beside them are one; many hardly dark colours add up to black by rounding | The first is a limit, named in `fixtures/w7/README.md`; the second is counted finely enough |

**The fourth reading** (26 Dec 2026, the same reviewer, on those fixes). Verdict: not ready. Of the 9, five were closed; four were open for others of their kind. 11 findings:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical | A shadow that stands a little further off doubles thin letters: "Biillll IIIIII:: 11..250,,00" | A copy is known by its own shape and by the letters around it, however far the shadow stands. 126 pages with shadows, printed by Edge, read exactly |
| 2 | critical | What nobody knows about a point counted only for the nine fixed ones, so a cover that is in doubt on the others left the letter read | It counts for all: a letter is seen, or not seen, only when no doubt can change it |
| 3 | critical | A letter was looked at all over its box, so a cover that hides only its ink (bars over the strokes of `II`) left it read | It is looked at where it has ink, in parts of equal ink. What has its own colour is held against its whole room, where it hides it by filling the gaps |
| 4 | critical | Programs fill whole dots of a screen for what is thinner than one: pictures, cuts and boxes without width hide a line that is read | They hide as much there as a line without width; where only that hides a letter, the file is refused |
| 5 | critical | A real letter is dropped as a copy because of letters far away on its line | Only neighbours tell a copy |
| 6 | critical | A real point beside `$`, `B` or `v` is taken for a dot of a line to write on: "$.15" is "$15" | A point beside a digit is never dropped: it stays, or the file is refused |
| 7 | important | Coarse dashes hide text a person sees, where the line is thin | A dash hides where it is, whatever the line's width |
| 8 | important | Words typed on a line of dots are refused | Read; a dot that is written on is not asked about |
| 9 | important | Many cuts as far from one another as the points get through by chance | The points are strewn inside parts of equal ink, no two readings alike, and cuts thinner than a dot are in doubt |
| 10 | minor | Text set close in narrow fonts is refused | Read, as long as each letter goes on by most of its own width |
| 11 | minor | A test took every `-` away before it compared | It compares whole lines, with every hyphen, and struck text keeps them |

While fixing these I found one more: two white pieces, each over half of a letter that is drawn as a shape, took it away unseen. White pieces are added up now.

**The fifth reading** (26 Dec 2026, the same reviewer, on those fixes). Verdict: not ready. Of the 11, seven were closed, also for others of their kind. 9 findings, of which only the eighth came with the fixes:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical | A letter of which a small part is covered is read as whole, though it looks like another one: a white box on each 8 of "Pay 8800 EUR" shows "Pay 3300 EUR" | Read, and marked `PARTLY`: Delego knows that a part is out of sight, not what a person takes the rest for. A line through or below the text takes nothing away |
| 2 | critical | A point in sight between two letters is dropped where the letters beside it lie on points too: "acmer.eu" is "acmereu" | The file is refused, unless three dots of the same row stand free beside the word; text on such a row is marked `PARTLY` |
| 3 | critical | Thin boxes inside a drawn letter (Type3) hide more on a screen than the reader thinks | They may hide as much as thin boxes do elsewhere: where only that hides a letter, the file is refused |
| 4 | critical | The same letters drawn again in the colour of their ground hide the first ones, and count as a harmless copy | A map of the page says which colour stands where. Letters in the colour of their ground are marked `WHITE`, and are no copy of others |
| 5 | critical | A dark ground made of thin lines, of letters or of light layers is not noticed, so a black line hides a yellow minus and "-5" is still read | The same map: a line is seen itself only where it stands out from what is below it. Where nothing is known of the ground, it hides |
| 6 | critical | Two real letters become one because of a doubled neighbour that nobody sees: "Class II" is "Class Im" | Only neighbours that a person sees tell a copy |
| 7 | critical | Some shadows still change a text: "..." is "....", "to Hl. 1l" is "to Hl..1l" | One wide letter that surely stands twice tells the step for all around it. A word of narrow letters only, with a shadow beside it, refuses the file |
| 8 | important | Ordinary pages with words in code are refused, as the ground of one line comes close to the underscores of the line above | Where the doubt comes only from the edge of one box, the text is read and marked. Of 72 such pages 9 are refused, where 21 were; of 64 with a highlighted paragraph 5, where 27 were |
| 9 | minor | Text with a blurred shadow is marked `PARTLY` | It is not any more: a letter's own faint copies take nothing of it away |

The reviewer adds that with two limits written down (a font of the file may draw other letters than it names, and text in the colour of its ground is read) no agent should rely on this reader alone for a stranger's file. Delego does not: whatever stands in such a file is untrusted (ADR-037, 10).

While measuring these fixes I found three more: text filled and lined in one colour was marked white, for it stood on itself (seen in a real manual); a hyphen or `=` struck by a line no longer than itself was lost; and a small file could make the library keep 880 MB of a surface of triangles, which has a limit now.

**The sixth reading** (26 Dec 2026, the same reviewer, on those fixes). Verdict: not ready. The nine were closed or, for two, much better. 6 findings; the first two are about ordinary tables, and were there since the first version:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical | In a table whose cells have several lines, the lines of neighbouring cells are mixed into one another: 103 of 216 cells of a plain web table, all of them where the text is justified | What is drawn beside a line is read with it only when it goes on from the letter before; otherwise it is a line of its own. Each cell is in one piece, for three programs |
| 2 | critical | Numbers of neighbouring cells without room between them become one: "Bolts 7 500 30" is "Bolts750030" | A drawn line between two cells is a tab, also one of dots or dashes, and so is a gap between two numbers that were written apart |
| 3 | important | A file of W7 is marked `PARTLY` at some readings and not at others, so a test fails 5 times of 40 | What a letter lacks by a hair at its edge does not mark it. W7's PDFs, 40 readings each: always the same answer |
| 4 | critical | A thin line through letters excuses what something else covers there | Not where the other thing hides more than half of what is there |
| 5 | minor | A page of many windows takes 32 seconds of processor time to be refused | What each window costs is counted: 5.5 seconds |
| 6 | minor | Three sentences in the README are not exact | Corrected |

What no reading of this kind can close, in the reviewer's words: a font whose shapes are others than its names say, words drawn as shapes, and text in the colour of a picture or a gradient behind it. So the README and `docs/security.md` say it plainly: Delego finds text hidden in the usual ways; it cannot prove that a PDF made to deceive looks the way it is read; before a decision rests on a stranger's PDF, look at the page itself.

While fixing these I found more, each fixed with a test:
- a page as large as a country ended the reader without a reason (the fuzzing found it);
- small files whose one drawing, one line, one window or one letter has very many corners took from 1 to 7.7 GB. The containment ended them safely, but without a reason a person could read. Each has a limit now, and refuses with the page, or is read;
- the first form of the second fix parted words that are written over upright lines ("P\tay\t880\t0"). A line parts only what was written apart.

One test of mine changed with these: an upright line drawn over the point of "7.5" may now also be read as a tab beside the point. The digits stay apart, and the mark is still asked for.

**The seventh reading** (26 Dec 2026, the same reviewer, on those fixes). Verdict: not ready. The six were closed or, for the second, better. 6 findings, all about numbers and words in tables and all fixed:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical | Numbers of neighbouring cells without lines still become one where a program draws each digit by itself, at sizes that are no whole number of dots: 108 of about 340 pairs | A digit is of another number when it stands further from the one before than the nearest digits of its row do, whatever text they are in. 0 of 340 |
| 2 | important | A raised number a little apart from its number is cut from it: "19 99" for `19⁹⁹` | Digits at two heights are never two numbers |
| 3 | important | An upright line parts a number that is set wide over it, also a line that nobody sees | A line parts only what is also further apart than what stands beside it, and only a line that changes the page |
| 4 | important | `10⁶` on many web pages is drawn after its sentence, and was read far from it | A small number right after a letter, over no other, joins its line |
| 5 | minor | Cells without lines and hardly any room are still mixed at times | 2 of about 3,500; named in `fixtures/w7/README.md` |
| 6 | minor | README sentences; `Bolts7`; two files that take 650 to 730 MB | Corrected; `Bolts 7`; refused with 300 MB |

Afterwards 56 more pages, made by Word and Excel with seven fonts in four sizes: of 280 rows of numbers four were read joined, all in the one table whose cells touch, as they look; every paragraph was read as written but for three whose letters are set 1.5 points apart, which are read with blanks between them (named in the README).

**The eighth reading** (26 Dec 2026, the same reviewer, on those fixes). Verdict: "not ready, but close". 6 findings, again about numbers, all fixed:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical | Many fonts set two `1` nearer to one another than other digits, so `4711`, `2011` or `FP11` set a little wide fall apart | Counted as wide as other digits, and how wide a number is set is also told by the rest of its line. Tried with five lines of numbers at seven sizes and spacings in 272 fonts: seven of these still part some numbers, in lines of nothing but numbers set wide (named in the README) |
| 2 | critical | Of a raised number that is drawn later only the first digits are taken: `7² kg` for `7²·⁵ kg` | All of it is, with its point or stroke |
| 3 | critical | Another raised sign earlier in the line, as in `1st` or a source's number, takes the next power away from its number | A raised number is looked for beside its number first |
| 4 | important | A large word with two small lines beside it, as in the head of an invoice, refuses the file | The two small lines are read after the word. Of 300 such heads, made at random and printed by Edge, 20 were refused before and 2 are now |
| 5 | minor | The second line of a caption is pulled to a large number beside it | Not when it is as small as that |
| 6 | minor | Two sentences missing in the README | Written |

**The ninth reading** (26 Dec 2026, the same reviewer, on those fixes). Verdict: not ready. The six were closed, but two of the new rules changed numbers that the reader had read right before. 5 findings:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical | A number in a row below a heading is moved into the heading, where it comes to stand right below a letter's end: "Paid 500" over "sent 941 EUR" is "Paid 500₉₄₁ EUR" | A row goes on in itself. Signs taken for a raised number are given back where the text goes on below other letters |
| 2 | critical | Beside a row of ticks or marks two numbers become one ("12 250"): how wide such a line is set was taken from the gaps between its cells | That may count by no more than fonts really move digits. Of 1,075 pairs in tables of ticks 185 were joined; none is now |
| 3 | important | Two small lines beside a large word still refuse the file when large text follows | Read. Of 120 pages with such groups 62 were refused before the eighth reading's fixes, and 8 are now |
| 4 | minor | In very tight cells the blank between a number and a word is lost more often | As before |
| 5 | minor | A fraction without its line is not always refused: `Dose 25` with a small 10 over a 5 is "25¹50" | Two signs of one size, one above the other, refuse the file. A fraction set as a formula may still be read in two parts; named in the README |

**The tenth reading** (26 Dec 2026, the same reviewer, on those fixes). Verdict: not ready. The five were closed. 3 findings, one of them in every version so far:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical | A raised number leaves its word for the end of another row that stands about as high as it: `Rent 19⁵⁰` beside a cell of two lines that ends in `EUR 12⁹⁹` is `Rent 19⁵⁰`, `99` and `EUR 12`. After an index and a power side by side every later raised number of the line is lost (new with the last fixes) | Only letters of about one size are a row. In the reviewer's 60 pages of five such numbers each, 2 stand wrong, and 164 did |
| 2 | critical | A letter of which the font says that it is a control sign is read as a blank, with nothing said of it: `Do not pay` as `Do      pay` (in every version so far) | A shape that is seen and of which its font says a blank or a control sign refuses the file. About 26,000 signs were tried as what a font may say: none makes a drawn letter vanish any more |
| 3 | minor | The README says less than what is read of fractions of words, and of a number or a sign above a small word | Said |

Behind finding 2 stood an ordinary case. Some fonts draw a capital and its accent as two signs, and the file names only the letter: `Îmi` in Cambria printed by Edge was read as `I mi`, and a Word document with such a word was refused whole. Both are read now.

**The eleventh reading** (26 Dec 2026, the same reviewer). It was also asked to look beyond the last fixes for every way in which something seen could be missing without a word. Verdict: not ready. The three of the tenth were closed. 6 findings, all but one in every version so far:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical | The words of a note with the mark "invisible" are read, though Edge does not show them | Programs differ in which notes they show so. One that has a drawing refuses the file |
| 2 | critical | A letter that the library does not find in a font of an unusual build, or cannot draw, is read as a blank, with nothing said of it. Other programs draw it | A sign of which nothing says what it is refuses the file, also when nothing seems to be drawn for it; and so does one that the font does not have where a list calls it a blank |
| 3 | critical | A list that says of a letter a blank and an unseen sign hides it (what was left of the tenth reading's finding 2) | Such a text is no letter, and refuses the file as a blank does |
| 4 | critical | Fields that a program draws by itself and that the reader passed over: a list to choose from, a choice without its word, an empty drawing, a file that asks for new drawings | They refuse the file |
| 5 | critical, rare | `10⁷` is read as `107` in 12 of 720 cells of a table at line height 1: Edge writes one size as two numbers that differ in the seventh digit, and the line moved up to the "larger" word | A letter counts as larger from a thousandth on |
| 6 | minor | An accent that its font does not name may be a whole word two lines away; one rule for rows of numbers | Bounded to how large and how far off accents are; the reviewer's rule. In the 64 pages of five raised numbers each, 0 stand wrong now and none is refused |

While these were compared, one more came up: a word beside a cell of a table was parted after its first letter (`Y`, `ard`) where the next letter stands far under it. It is one word now.

**The twelfth reading** (26 Dec 2026, the same reviewer, on those fixes). Verdict: not ready. The six were closed. 3 findings, all in every version so far:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical | After an instruction that a program cannot carry out (`/C cs` with a colour space that is none) Edge and Windows stop drawing the page, and the reader reads on: "Do not", which everybody sees, becomes "Do not pay 500 EUR" | Nothing is taken any more but what the format describes: every instruction's numbers, colour spaces, functions, colour profiles, states, masks, patterns, shadings, small pictures and what a page and a form say of themselves (`whole.rs`, `spaces.rs`, `functions.rs`, `program.rs`, `profiles.rs`). A page of anything else is refused |
| 2 | critical | A note's drawing that no program shows is read: drawings for its states where its kind has one, a field that does not say its kind, a box to tick with one drawing | They refuse the file. So do the other cases in which only one of the programs draws a note |
| 3 | critical by the rule, small | The name of a push button that a program writes itself, where the file asks for that and the button's own drawing shows no letters | Refused |

For the first finding Edge, Windows and the reader were asked at once what about 2,000 small pages show, each with one thing in it that may be right or wrong. No page is left that is read and that one of the two does not show. The two do not stop at the same faults: whole numbers written with a point stop Windows, a second `Q` too many stops Edge. While these were compared one more fault came up. The PDF library does not know that a page may say what it means by plain grey (`DefaultGray`), nor does it take an odd colour profile as programs do, so black could be white with no mark. Both refuse the file, and the 51 colour profiles found in this computer's pictures are read in black and white as both programs show them.

**The thirteenth reading** (26 Dec 2026, the same reviewer, on those fixes). Verdict: not ready. The twelfth's three were closed on their own files. 11 findings:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical | The form of a mask was not looked at: without a frame, or with a matrix that is none, both programs stop there | A mask's form must have what the programs want of it |
| 2 | critical | A function of several parts whose first part has no room (a bound at the start of what it takes): both programs show white, the reader said black | Every part that a colour touches is gone through. Where they differ, nobody knows the colour, and the file is refused |
| 3 | critical | A part for later formats inside another one (`BX BX`) stops Windows | Refused |
| 4 | critical | The small programs that mix a colour: numbers that Edge or Windows cannot keep stop them, and right at a bound one shows black and another white, for some keep a number in four bytes and others in eight | Each number is now a span of all that any program could have for it. A colour whose span is wide is no colour anyone knows, and refuses the file |
| 5 | critical | A colour profile much darker than real ones makes a light ground black in Edge, under black words | Profiles are held between two bounds, set by the real ones. Greys and lights that a page measures itself too |
| 6 | important, new with the last fixes | 19 of 65 ordinary web pages printed by Edge were refused: those with see-through, repeating or round colours that go over into one another | Both answers of each comparison are followed. All but one are read again (a round one that repeats around a point beside its middle), and such a page is a fixture now (`fixtures/w7/colours/`) |
| 7 | minor | Letters and drawings larger than a program can reckon with stop Edge | Refused |
| 8 | minor | A tile that repeats a hundred thousand times over a page is still not drawn in Edge after seven seconds | Kept: it comes later, and no page of that kind says otherwise |
| 9 | minor | 1,500 notes that share 100,000 drawings take the reader half a minute | Counted as instructions are |
| 10, 11 | minor | A comment in the code; a tile that names nothing it uses was refused | Corrected; read |

What the programs make of numbers was measured first: about 400 small pages with one sum each, dark when it is as the format says. So was how they go from one colour of a table to the next.

Found while checking these fixes, each with a test now:
- Edge stops at twelve small enlargements in a row, whose product is too large for it, and at a filled rectangle that reaches farther than about two thousand million points of the screen. All enlargements are followed together now, and what is filled may reach a hundred million points from where the page begins.
- The PDF library has 256 steps for each number of a colour, so at a bound of exactly one half it mixes another colour than both programs. The span of a colour holds its nearest step too.
- A colour profile whose table is cut off at its end was read.

**The fourteenth reading** (26 Dec 2026, the same reviewer, on those fixes). Verdict: not ready, for one reason. The thirteenth's findings were closed, and nothing was read wrong. 5 findings:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | important, new with the last fixes | An ordinary tint of a spot colour refuses the whole file when the colour comes from a table of many places, as printers' programs write it: 95 of 99 whole percents with 255 or 256 places | Between two places of a table a value goes evenly from one to the other, so the least and the most stand at the places themselves. They are worked out exactly now, and all 99 are read |
| 2 | minor, older | Letters in the colour of a wide line, right beyond its flat end, are read and marked as white | A line with flat ends is ground as far as it goes and no farther |
| 3 | minor | A colour wheel that a program works out from angles is refused | Kept: rare |
| 4 | minor | A grey measured with a `Gamma` of 3 or more is refused | Kept: real ones are read |
| 5 | minor | Something harmless and enormous off the page is refused | Kept |

Found while checking the first: two colours of which programs show one and the PDF library mixes another could differ by a tenth and still count as the same, so a grey that hardly anyone sees was read without a mark. They may differ by three hundredths now. About 700 tints of tables with one to four inks are read all the same.

**The fifteenth reading** (26 Dec 2026, the same reviewer, on those fixes only). Verdict: not ready, for one small reason. The tables and the narrower span are right: 324 random tables were held against Edge, Windows and a value worked out apart, none wrong, and about 1,900 ordinary tints gave one refusal. 2 findings:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | important, new with the last fix | Where a page is skewed, the flat end of a line leans over, and the ground ended square: red words on that red line, which nobody sees, lost their mark | The ground of a line is its real outline now, with its ends and corners, as for what covers letters |
| 2 | minor, older | The ground of a line was held to be too large at its corners, or where a page is stretched one way only, and wiped out that of a box beside it | The same outline |

**The sixteenth reading** (26 Dec 2026, the same reviewer, on that fix). Verdict: not ready. 3 findings:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical, older | The PDF library makes one outline of a wide line. Where the line is wider than its path is long or round, the two sides of that outline pass each other and leave a hole that no program shows: a word below such a line was read, and nothing said so | A line is made of pieces now (`wide.rs`): a box for each straight part, what stands out at each corner, and its ends. What is in any of them is in the line |
| 2 | important, new with the last fix | The same hole in the ground: red words on such a red line lost their mark | The same pieces |
| 3 | important, older | A dot, which is a line without length, that Edge draws and Windows does not, or the other way round | What only some programs draw is held apart. A word that only it could hide refuses the file |

What the two programs fill was measured first: 210 random wide lines, 243 kinds of lines without length, points named twice, and then 900 random wide lines and small curves over a word. For lines with corners both fill exactly what the format says, however short they are. They differ at the inner side of a curve that is tighter than half its line's width, at the outer side of one much tighter, and beyond the ends of a box without height.

**The seventeenth reading** (26 Dec 2026, the same reviewer, on that fix). Verdict: not ready. 5 findings:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical, older | The PDF library hands a path of four lines on as the box around it when each is nearly level or upright, and measures that by the path's own numbers. On a page drawn a thousand times larger that is several points: a slanted shape that passes below a word covered it, and the word was dropped as hidden | Each path is followed beside the library (`boxes.rs`). One that it takes for a box and that is more than a quarter of a point off on the page refuses the file |
| 2 | critical, older | A frame that comes back to its beginning without being closed was drawn as closed. Edge leaves that corner open, and Windows closes it | Where a line comes back to its beginning without being closed, that corner and its ends are in doubt |
| 3 | critical by the letter, made for it | Very small curves that run to and fro, in a wide line with round corners | The outer side of a tight curve is in doubt whatever the corners are |
| 4 | important, older | A sharp corner whose point is named twice: Windows cuts its tip, Edge does not | What is within the cut is there, and the tip is in doubt |
| 5 | important, new with the last fix | A line of 48,000 wide curves took 1,968 MB, and 21 KB of curves 23 seconds | The parts of a line have a limit, and their corners are counted as work: both files are refused within a second |

While that was fixed, 27 pages asked Edge and Windows what they do with other instructions inside a path. One more fault came out: a form drawn between a path's points and its painting. Both programs keep the path, and the library loses it. Such a file is refused.

**The eighteenth reading** (27 Dec 2026, the same reviewer, on that fix). Verdict: not ready. 5 findings:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical, older | A slanted shape still passed for a box in four ways: in the drawing of a note, which is made as large as its place; in a letter far longer than the page; in a letter's drawing that was a mask or a pattern first; and after a curve without a beginning | How far off a box may be is noted while the file is walked through (`boxes.rs`), and judged where the library draws it, by how large it is there. What is drawn before a path begins counts for nothing |
| 2 | critical, older | The library draws nothing for a pattern whose drawings stand less than 1/256 apart by its own numbers, however large that is on the page. Words below it were read without a sign | A step that small refuses the file. The other places where the library takes a small number for nothing were looked up and tried: letters below such a gradient or mesh are refused already |
| 3 | critical by the letter, older | Dashes around a box begin at another corner in Edge than in the library: a word was read where Edge hides it, and dropped where Edge shows it | Nobody says from which corner they go, so all of the line is in doubt. The same held for thin ones over a sign, found while this was fixed |
| 4 | important, new with the last fix | A full page with one line of a pen around it, or a chart line through it, was refused as too large | Each letter is asked only about the pieces of a line that are near it. Such a page takes less than a tenth of a second |
| 5 | minor, new with the last fix | A shape in small numbers refused the file also where no letter is near | It refuses only where it reaches a letter |

One older test failed by chance about once in some hundred runs: its sign stood right where half of it is in sight. The example was moved from that edge. Then all tests of the reader ran 400 times each, and none failed.

**The nineteenth reading** (27 Dec 2026, the same reviewer, on that fix). Verdict: not ready. 5 findings, all in files made to deceive:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical, older | A slanted shape still passed for a box in a letter drawn in the colour of the text: there the library does not say that it takes something for a box | Each path in a letter's drawing is looked up among the paths that the library takes for a box |
| 2 | critical, older | A shape so small that the library takes it for a box may stand on its corner, or be a needle. A wide line around it goes elsewhere than around a box | How far its sides lean is noted too, and the line around one that leans much is not guessed at |
| 3 | critical, new with the last fix | A pattern whose step is just above 1/256 is just that in the library, which keeps the number in half as many bytes, and draws nothing | Steps and sizes of patterns are compared as the library keeps them |
| 4 | critical by the letter, new with the last fix | Words in the colour of a doubtful shape below them were read without a mark | What stands on a shape that programs do not draw alike is not read, until something that is known lies over that shape |
| 5 | critical, older | A font without names of its own takes those of the page. Its letters were looked at once, though each page's names may stand for something else | Which names a drawing took is kept, and where others stand under them the file is refused |

Two smaller things came out of trying these in Edge and Windows. A point that a sharp corner sends out very far is left out by Edge where the shape is a closed needle. Windows leaves out a line whose middle is outside of the page, once the page is drawn larger. Neither is guessed at any more. And each box is now known by its own numbers, so one that is askew no longer makes the others of the file doubtful.

**The twentieth reading** (27 Dec 2026, the same reviewer, on that fix). Verdict: not ready. 3 findings:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical, older | A letter that is a drawing begins with what the page has where it stands: its colour, how clear it is, how wide lines are. It was looked at once, so a letter first drawn clear or thin, and then solid or wide over words, hid them without a sign | What each drawing takes from the page is kept (`around.rs`), and it is looked at once for each such state. Where Edge and Windows begin lines differently the file is refused |
| 2 | critical by the letter, new with the last fix | Of a closed needle with two very sharp corners Edge leaves out the whole line, not only the points | All of such a line is in doubt |
| 3 | rare, new with the last fix | Words on something that not every program draws alike were refused also where they stand out from both: the percent on a slice of a pie, a label on a wavy line, a cell with a corner a hair off | It is kept which two colours may be there, and only a letter in one of them refuses the file |

Trying the first one in Edge and Windows showed more, all older: text drawn with a clearness of its own on a page that is clear was counted as hidden, though a person sees it; a letter that does not say its kind first is drawn by Edge and not by Windows; a picture in a letter that says it is only a shape is drawn by both and not by the library. The first is read now, and the other two refuse the file.

**The twenty-first reading** (27 Dec 2026, the same reviewer, on that fix). Verdict: not ready. 6 findings, the first four in letters that are drawings:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical by the letter | A drawn letter in several colours, or with a picture or lines, was read without the mark "white" where all of it has the colour of its ground | What the lightest and the darkest of a letter's colours are is kept, and it is marked where both are its ground's |
| 2 | critical, new with the last fix | Where the page fills with a pattern Edge stops at a drawn letter with lines, and Windows shows nothing of a page that fills with a gradient. The text after it was read | A drawn letter that shows something is not read there |
| 3 | critical, older | A line in a drawn letter hides more than was taken into account: with sharp corners, with the page's round ones, or where the font's matrix turns it | The room of such a line is worked out as that of any other line |
| 4 | critical, older | Edge cuts a letter that says it is only a shape to the box it names, and Windows does not | Such a letter is not read when it reaches out of its box by more than a hundredth |
| 5 | minor | A letter looked at once for each colour of the page took its time each time without being counted | The work is counted, and the file is refused as too large |
| 6 | minor | Two comments and a sentence of the README no longer said what the code does | Put right |

Trying these in Edge and Windows showed two more, both older: a font that names two letters for one code (Edge takes the last, Windows the first), and a font whose matrix moves its letters, which the library leaves out. Both refuse the file. Breaking rules on purpose showed one that came with these fixes: a picture in a drawn letter whose mask is finer than the picture could count as drawing nothing, and the words below it were read. Each dot of the mask is asked now.

**The twenty-second reading** (27 Dec 2026, the same reviewer, on that fix). Verdict: not ready. 11 findings, nearly all in fonts whose letters are drawings, of files made to deceive. From here on fewer such fonts are accepted, in place of following what each program does with them:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | critical, older | Drawn letters in a text that is drawn unseen, or as lines: each program shows others of them | They are read only in a text that is filled; a shape in an unseen text is hidden, all else is refused |
| 2 | critical, older | After a state that a form takes back and never kept, Edge shows nothing more of the form | The file is refused when something follows it |
| 3 | critical, older | A page that says it draws in a pattern and never in which ends there in Edge | The file is refused when something is drawn so |
| 4 | critical, new with the last fix | How far a font may move its letters was measured by the font's size and not the letter's | No move is accepted |
| 5 | critical, new with the last fix | How far a shape may reach out of its box went by its larger side, which a far point makes larger | Each side by itself: a twentieth of a point on the page, and at most a quarter of the side |
| 6 | critical, new with the last fix | A letter of two colours on a ground of the same two was not marked, nor one drawn through a faint mask, and a black one with a faint shadow was | Up to 16 colours of a letter are told apart, each as clear as it is |
| 7 | critical, older | Letters far smaller than their font says were not marked as tiny, and ones of a usual size in a font of one point were | It goes by the letter's shape on the page |
| 8 | critical, older | For a name without a drawing Edge draws the font's `.notdef` | The file is refused where the font has one |
| 9 | important, new with the last fix | Letters of a printer's dots may reach a tenth of a dot out of their box, so a full stop could refuse the file | Closed with 5 |
| 10 | critical, older | A font's matrix that is missing, all noughts, or begins with nought is replaced by programs, each with its own | The file is refused |
| 11 | minor | Three sentences of the README | Put right |

Trying the seventh showed what matters more than all of them, for honest programs write such files: in a font of drawn letters whose size says nothing, as the converters of older LaTeX papers write them, each gap between two words was read as a tab. The size is now taken from the letters themselves there.

**The twenty-third reading** (27 Dec 2026, the same reviewer, on that fix). Verdict: not ready, but close. 3 findings, all new with the last fix. From this reading on each finding is sorted: a file that an honest program writes, a break of the containment or of a limit, or only a file made to deceive.

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | important, an honest file | An emoji or another drawn letter in a line that an office program makes bold with a line around its letters refused the file, though Edge and Windows draw it as any other | It is read as if it were only filled, as both draw it (30 pairs of pages) |
| 2 | important, an honest file in rare cases | One very high or wide sign made a whole font count as larger than it is, so all its words and numbers ran together | A font is as large as its largest sign that is not far larger than the one in the middle; a point, a dash and a brace count by their width |
| 3 | minor, an honest file | The Arabic and the Persian nought and the Arabic stretching sign were marked as tiny in usual sizes | They, and three such Greek and Armenian signs, are left out of that rule |

**The twenty-fourth reading** (27 Dec 2026, the same reviewer, on that fix). Verdict: not ready, because of the first finding only; the three of the reading before are closed, and nothing breaks the containment or a limit. 2 findings:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | important, an honest file | Narrow letters (`i`, `l`, `1`, `[`) in a font of their own were taken for large braces, so the mark of a note left its number: `500i and 300ii` was read as `500 and 300`, `i`, `ii` | Only a sign that hangs below its line counts as a brace. 618 lines of 103 words in three fonts give what a font of a right size gives, but for a few raised commas and points, as before |
| 2 | minor, a file made to deceive | A font of drawings whose list of widths holds no numbers was read again, though Edge then shows other letters | It is refused, and so is one without such a list |

**The twenty-fifth reading** (27 Dec 2026, the same reviewer, on that small fix). Verdict: not ready for one small thing, which needs no further reading once it is in with a test and the reviewer's own trials show it cured. Both are so. 2 findings:

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | important, an honest file in rare cases | The narrow letters still left their place where the font and its line are both turned over, as an old way of printing TeX does | Which side of a letter hangs below its line depends on both now. The reviewer tried the change in a copy first; `r3`, `r4` and `r6` of their trials give what they said |
| 2 | minor | The new check of the widths went through a list of any length once for each font: 14.8 seconds for 1,000 fonts that share one of a million | A list of more than 256 is refused, since a font of drawings has no more codes. This line the reviewer proposed, and did not read again |

**Limits** (more in `fixtures/w7/README.md`):
- A PDF says apart what shape a letter has and which letter it is. In a font the file brings along nothing tells one from the other, so such a file may show one word and give another.
- How much of a letter is in sight is worked out from points on it, so where about half of it is, a person may judge otherwise.
- Edge and Windows were asked what a person sees. Acrobat is not on this computer.
- Refused though nothing is wrong: Hindi, Thai and other writing whose signs stand on their letters; Hebrew or Arabic in one line with Latin letters; letters filled with a gradient; stacked fractions. The list is in `fixtures/w7/README.md`.
- ADR-037 (8) named a limit that this reader closes: a fault inside a page's own instructions no longer ends the page unseen, the file is refused. Silviu accepted the corrected sentence on 1 Jan 2027.

**Status (27 Dec 2026).** Done: commit d847a2e, Windows CI run 52131650889 green. The reader reads all three formats.

## T10.7 — Documents, from every way in

- **The records:** the original beside its reading, the reader's version, each passage's place; a migration behind a backup.
- **The ways in:** `document add`, the inbox and a source that syncs, with the same limits and the same refusals.
- **Always untrusted,** and the person's screens and confirmations say why.
- **Search, `source.read` and citations** work on the reading and name the place.
- **Backup, restore and retention** hold the original too. The run bundle names it by its SHA-256 and does not hold it (Silviu, 1 Jan 2027).
- **The reader where Delego is:** `delego-reader.exe` in the installer, the update package and the clean-machine run (`ci/package.sh` and its checks, `ci/package-install-test.ps1`, `tauri.package.conf.json`, README), from the task in which Core first starts it; until then no installed Delego needs it (T10.5).
- **How many at once:** a reading may take 512 MiB and 60 s, so Core and the worker bound how many run together, and neither waits for one on its own thread. A reading ended because Windows held much more for the whole computer may have been another one's fault: it is tried once more, alone (T10.5).

Done when: the ledger's, the store's and the tools' tests pass, with this task's independent review recorded.

### T10.7 design (1 Jan 2027, before its code)

- **Migration 0042.**
  - `readings`: one row for each document version that was read, with the SHA-256 of the kept reading and its size, the format, the reader's version and what was left out. The reading is kept as the bytes the reader answered, in a folder of its own, so it goes through the same check each time it is opened.
  - `passages`: the place, the marks and the whole words of cut ones. The index finds the last two columns' words too; the text never changes.
  - `sources`: by which way a version came (added, inbox, synced). Until now "untrusted" stood for "from the inbox", which is no longer so.
  - `document_removals`: one more reason, `NOT_READ`, with the refusal. `synced_files`: the refusal of the bytes last refused, and the version of the reader that refused them.
- **One transaction** for the version, its reading and its passages. No version stands without its reading. In a sync the event is in it too; for a file the person adds it is written right after, as before.
- **Passages.** Word: a paragraph or a table's row. PDF: a block of text on a page. Excel: rows that follow one another in a sheet and have the same marks, together up to 1,200 bytes, as "rows 2 to 14". What is longer than 1,200 bytes is split as a text's paragraph is, never at a cut word's hyphen.
- **Once.** The same file again answers the version it has. The same bytes elsewhere take the reading already there, if the same version of the reader and the same format made it. Only "Read again" reads anew (`ctl document read-again`; the button comes in T10.9). Adding to the inbox reads a file to know that it can be read, and keeps nothing of it: the run that names it reads it.
- **Turns.** Core reads one file at a time, the worker two; each on a thread of its own. Readings of both hold a lock file shared. One that ended because Windows held much more for the whole computer is tried once more with the lock held alone; if it ends so again, it is no refusal of the file: a sync stops there as incomplete and removes nothing.
- **A sync** skips a file the reader refuses, with the reason, and removes its document from view, as for one that is not UTF-8. It is read again when its bytes change or the reader does, and one on which the reader failed also at a sync the person starts. What was refused is forgotten once a whole listing no longer names the file. If the containment cannot be made, the sync ends as incomplete.
- **In a tool's answer** the text stays as it is. Beside it: each passage's place and marks, what was left out, and the original's SHA-256, which is how a run bundle names it.
- **A refusal's sentence,** and the one for what was left out, are written in one place, for `ctl`, the tools, the window and the confirmations.

### T10.7 record

**Built (1 Jan 2027).**
- **The records** (migration 0042, `delego-storage`, `delego-artifacts`): the reading beside its original, the place and the marks of each passage, by which way a version came. Whether a version is untrusted now follows from that way and from whether it was read, in one place.
- **The ways in:** `delego_tools::documents::Documents` for a file added and one of the inbox, the sync for a source, the same limits and the same words for each refusal.
- **Turns** (`apps/engine/src/reading.rs`): Core reads one file at a time and the worker two, off the async threads, with a lock file both share.
- **What a run gets:** beside the text its place, its marks, what was left out and the original's SHA-256. The run bundle holds them through the tools' receipts, and not the file (Silviu, 1 Jan 2027).
- **`ctl document read-again`.** The button comes with T10.9.
- **The installer** holds `delego-reader.exe`: `ci/package.sh` checks that exactly four programs are installed, `ci/package-install-test.ps1` and the clean-machine run have the installed one read a PDF.
- **In the window,** only the reasons: why such a document is not vouched for, and why a file could not be read.
- **A table of a PDF, Word or Excel file** is not imported yet. Core says so until T10.8.

**Measured** (release build): a contract of two pages is added in 0.2 s. The most a Word file may hold, 199,000 paragraphs, is added in 2.8 s, and another request waits at most 1.4 s for the database meanwhile. So one transaction for a version and its passages stays. Reading the inbox's files to know which are new takes 0.5 s for 20 files of 5 MB and 3.9 s for 40 of 16 MB, so it left the thread that answers everyone.

**A test made steady.** `q30_a_reader_that_will_not_end_is_ended_by_its_limits` failed once in six runs on a computer kept busy on purpose: the hostile program wrote letters so fast that the limit on what Windows keeps for it came before its time was up. It was ended each time. The test is now two (Silviu, 1 Jan 2027): letters with a pause, which only the time may end, and letters without one, which either limit may.

**Another.** `a_run_in_a_long_model_call_delays_neither_another_run_nor_a_cancellation` failed once beside other tests: it read the record between a run's end and the release of its lease, which the worker records one after the other. It now waits up to five seconds for the release and then checks what it checked before (Silviu, 1 Jan 2027).

**Rules broken on purpose.** 22 rules of this task were broken one at a time, and the tests noticed 17. The five they missed have a test now, and each was broken again to see it noticed: a removed document is not read again, a kept reading is checked as the reader's own answer is, a file the reader refuses is not put in the inbox, a file the same reader refused is read again only when the reader itself had failed and a person asks, and a file refused again after it came back loses its document again.

**Independent review (1 Jan 2027).** A reviewer that did not write the change read it whole, with probes of its own. Nothing critical.

| # | Severity | Finding | What became of it |
| --- | --- | --- | --- |
| 1 | important | The words a line's end cuts were looked for in the whole next passage, in a time that grew with its square: minutes for a file made for it, outside the reader, and a passage was found by words it does not hold | Of the next passage only the end of the cut word is taken, and the time grows with the text |
| 2 | important | A file refused, changed and refused again with other bytes was forgotten at the sync's end, so the next sync fetched it once more | Only the bytes this sync did not meet are forgotten |
| 3 | important | An update that began while Core read a document could not end: Core waits for the reading, the window gives up, and the document's answer is lost | An update is refused before it begins while a document is taken, and none is taken once it began |
| 4 | minor | A document read again was recorded after its version: a stop between the two left a version no event tells of | One transaction |
| 5 | minor | A row longer than one passage lost its empty first cells, so its values stood under other columns | It is cut at a cell or a word and never trimmed |
| 6 | minor | A sheet's name or a title with a quotation mark could go on as Delego's own words | It stands in marks it cannot end |
| 7 | minor | The inbox's files, now up to 16 MB, were read on the one thread that answers everyone | Read on a thread of their own, when a routine is enabled and when it comes due |
| 8 | minor | Forgetting a refusal changed a record with no event | `sync.refused_bytes_forgotten` |
| 9 | minor | The same request sent again while the first is answered was answered twice | Refused as still being answered |
| 10 | important | Found in the repair of 3: each file a sync reads kept an update out too, so a large or hostile source could do so for hours | A sync holds no update up. It is cut off, as by any stop, and closed at the next start |
| 11 | minor | Found in the repair of 7: a firing found due in time was recorded as missed when its ten minutes ended while the inbox was read | It is decided by the clock that found it due |
| 12 | minor | Found in the repair of 11: a computer that slept while the inbox was read ran the firing hours late, as on time | After more than those ten minutes the next look decides, by the usual rule |

The reviewer read the repairs again, with probes of its own, and found 10 and 11; then the repairs of those two, and found 12. Nothing critical or important is left. It also names an older limit, outside this task: a backup being checked, a run's proof being saved and the database being checked also hold Core's end, so an update asked for during a long one may still end half way.

15 rules of these repairs were broken one at a time too: the tests noticed 14, and the fifteenth (how far the end of a cut word is looked for) once its test was made stronger.

## T10.8 — An Excel sheet in the knowledge layer

- The person chooses the sheet, then the columns, as for a CSV. The preview, the native confirmation and the refusals are the same, and each relation rests on a sheet and a row.
- The maps are kept for each sheet. A newer version of the file waits with them, and its relations need a look.
- W7's sheets give exactly the relations W5's CSV files give.

Done when: `q29_*` for the import pass, with this task's independent review recorded.

## T10.9 — In the window

- Adding a document offers the new formats, and a refusal says its reason in plain words.
- Library, Related, reports and the relations to look at name the place: "page 3", "sheet Servers, row 12".
- The import asks for the sheet.
- What a reading left out or found hidden is shown with the document.

Done when: the fast tests pass, and the real window's test adds, reads and imports one file of each format.

## T10.10 — W7, the gate's workload

- **Through `ctl`, every protocol family:** W7's company goes in by the three ways, its sheets are imported, the scripted Cartographer proposes and the scripted person decides. What Delego knows at the end equals W5's truth.
- **A hostile document** a model obeys gains nothing.
- **Measured:** the time to read each file, and its size kept.
- **Live, once,** from the release window on a test data folder, on DeepSeek, at most 1 dollar in all. The measures are recorded as evidence.

Done when: W7 passes through `ctl` on every protocol family and the live run's evidence is recorded.

## T10.11 — A folder of Silviu's, read on his computer

- He chooses the folder at that moment. Delego only tries to read each file, in the same contained process, with no model and no network, and stores nothing.
- The record holds counts by format and by reason, and times. It holds no name, no path and no content.
- What it shows is fixed where it is a fault of the reader, with a synthetic file that repeats it, or written as a known limit.

Done when: the counts are recorded and each fault found is fixed or listed.

## T10.12 — Gate tests, suites, walkthrough

- `q29_*` and `q30_*` are named by id in `quality-gates.md`.
- The recovery, network and UI suites pass 20 consecutive runs each.
- Authority is unchanged, and this file records each independent review.
- The walkthrough is `docs/review/M10-documents-as-they-are.md`.

Done when: the gate passes.

## T10.13 — Delego installed for Silviu's daily use

After the gate, and only with his yes at that moment:
- **The package** gets a higher version, is signed, and installs on GitHub's clean Windows first (`clean-machine.yml`).
- **His data folder** is migrated behind a backup, which is checked before anything starts.
- **He decides** then which providers and data classes it starts with, and whether I-16 (a click in the notification centre) is built.
- **What he meets in use** is written down as it comes: it is the evidence M11 is planned with.

Done when: Delego runs from its installed place on his data, and he has done one piece of his own work with it.

---

## Exit gate

- [ ] ADR-037 is accepted, and `security.md` holds the reader's threat review.
- [ ] Q29 and Q30 pass:
  - each file is read exactly, with its places, or refused with its reason;
  - the same documents in these formats give the same knowledge as W5's;
  - the reader reaches no file, network or process, and nothing is read without its containment;
  - a hostile file gains nothing.
- [ ] W7 runs end to end through `ctl` on every protocol family, and once live on DeepSeek, within 1 dollar, its measures recorded.
- [ ] A folder of Silviu's choice was read on his computer, its counts recorded, each fault fixed or listed.
- [ ] Every earlier gate still passes: Windows CI on the gate's commit.
- [ ] The recovery, network and UI suites pass 20 consecutive runs each.
- [ ] Each change to `delego-ledger`, the dispatcher and its connectors, `delego-win`, the package check and the reader is reviewed independently, its findings fixed with tests and recorded here.
- [ ] Every new dependency has its row, and `cargo deny check` and `cargo audit` pass.
- [ ] Silviu confirms the walkthrough.

Then Delego is installed for his daily use (T10.13), and M11 is planned with what that use shows.
