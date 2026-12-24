# M10 — Documents as they are: PDF, Word and Excel

Status: **task list written on 23 Dec 2026** (T10.0), the day M9's gate passed (Windows CI run 51198094187 and Silviu's confirmation of the walkthrough). The tasks are done in order, from T10.1, with one change (Silviu, 23 Dec 2026): T10.3's decision came before T10.2, which waits for tauri 2.13.1 to be two weeks old (26 Dec 2026, 22:29 UTC). T10.4's fixtures came before it too, the same day. So does T10.5, the reader's process (Silviu, 23 Dec 2026): it needs no parser and nothing of tauri, so it need not wait. T10.2 is done as soon as it can be, and before T10.6, which brings the parsers; T10.5's tests then run again on the updated packages.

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

**Not here:** no installed Delego has the reader yet. It goes in the installer with the task in which Core first asks it for a document (T10.7).

## T10.6 — Reading the three formats

Inside that process, one format after the other: Excel, Word, PDF.
- Each of W7's files gives exactly its text and places.
- Each file to refuse is refused with its reason, and each hostile file ends as ADR-037 says.
- The readers are fuzzed, as the stream parsers are.
- **In memory only** (T10.5's third reading): the reader can write no file, so no parser that puts a part of its work in a temporary file is of use here.
- **A sheet's name as a person sees it** (T10.5's second reading): characters nobody sees are taken out of it, and blanks at its ends. Two visible sheets whose names then look the same refuse the file with a reason that says so.

Done when: `q29_*` for the readings and `q30_*` for the hostile files pass, with this task's independent review recorded.

## T10.7 — Documents, from every way in

- **The records:** the original beside its reading, the reader's version, each passage's place; a migration behind a backup.
- **The ways in:** `document add`, the inbox and a source that syncs, with the same limits and the same refusals.
- **Always untrusted,** and the person's screens and confirmations say why.
- **Search, `source.read` and citations** work on the reading and name the place.
- **Backup, restore, retention and the run bundle** hold the original too.
- **The reader where Delego is:** `delego-reader.exe` in the installer, the update package and the clean-machine run (`ci/package.sh` and its checks, `ci/package-install-test.ps1`, `tauri.package.conf.json`, README), from the task in which Core first starts it; until then no installed Delego needs it (T10.5).
- **How many at once:** a reading may take 512 MiB and 60 s, so Core and the worker bound how many run together, and neither waits for one on its own thread. A reading ended because Windows held much more for the whole computer may have been another one's fault: it is tried once more, alone (T10.5).

Done when: the ledger's, the store's and the tools' tests pass, with this task's independent review recorded.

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
