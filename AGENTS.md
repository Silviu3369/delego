# AGENTS.md — Delego

Instructions for any AI coding assistant working in this repository: Claude Code, Codex, Cursor, Gemini CLI, Aider or any other tool. This file is the **only** source of agent instructions. Tool-specific files such as `CLAUDE.md` only point here and never add rules of their own (ADR-027).

You are helping build **Delego**, a local-first Windows desktop platform where AI agents do work under authority the user grants, with any model the user chooses (hosted or local). The product is the control: authority, durable execution, recovery, provenance and inspectability. Models, providers, the UI framework, MCP and the AI tools used to write the code are replaceable parts.

## Read first

1. `docs/architecture.md` — what Delego is and why (canonical)
2. `docs/security.md` — threat model and rules
3. `docs/model-gateway.md` — providers and models
4. `docs/decisions.md` — accepted decisions (ADRs)
5. `docs/quality-gates.md` — the tests that decide when a milestone is done
6. **The current milestone file** in `docs/milestones/` — this is your work list
7. `docs/ux.md` — the desktop app's structure, screens and UI rules (ADR-032), for any UI work

`docs/ideas.md` holds proposals that are **not** accepted. Do not implement anything from it unless a milestone task says so.

**Current milestone: M10 — documents as they are: PDF, Word and Excel (`docs/architecture.md` §21).** Its task list, `docs/milestones/M10-documents-as-they-are.md`, was written on 23 Dec 2026 with Silviu's decisions (T10.0); its tasks are done in order, from T10.1, and ADR-037 is accepted before any code of the reader (T10.3). (M0 and M1 gates passed on 1 Nov 2026; M2's and M3's on 13 Nov 2026; M4's on 14 Nov 2026, Windows CI run 43622359584; M5's on 1 Dec 2026, Windows CI run 46649720238; M6's on 7 Dec 2026, Windows CI run 47703582321; M7's on 11 Dec 2026, Windows CI run 48836232362 and the clean-machine run 48836608958; M8's on 18 Dec 2026, Windows CI run 50371128804; M9's on 23 Dec 2026, Windows CI run 51198094187; M5's to M9's each with Silviu's confirmation of its walkthrough.)
Update this line when a milestone gate passes.

## How to work

- Work only on tasks in the current milestone, in order. If something outside it seems necessary, say so and ask; do not start it.
- For any invariant (state transition, policy rule, recovery rule): write the test first, then the code.
- One task at a time. Small commits with clear messages that name the task id (for example `T1.3: policy table tests for standing grants`).
- Before saying a task is done, and before every commit, run `bash ci/check-all.sh` (every check, stops at the first failure) and report the actual output, not a summary of what you expect. Never chain checks with `&&` inside a script that commits: a failing check must stop the commit.
- CI usage. The repository (`Silviu3369/delego`) is public since 18 Dec 2026 (Silviu, to finish M8's gate; until then it was private, within the $12 of Actions a month that GitHub Free includes for private repositories, Silviu, 6 Nov 2026). Standard runners in a public repository are free (`docs/sources.md`), but everything pushed, its history and CI's logs are public: nothing secret, no personal data beyond the commit author, and nothing from `research/`. The local `ci/check-all.sh` is the main check; CI on a clean Windows is the second. CI runs only for pushes to `main`, never for documentation-only pushes (`docs/`, root `*.md`). Push to `main` once per finished task, before ticking a milestone gate, and after a dependency update; work in progress is backed up to the `wip` branch, which runs no CI (`git push -f origin main:wip`). A manual run (`gh workflow run ci`) only for risky Windows-specific changes. Re-run only a failed job, and only after reproducing the failure locally; never re-run a green run. `ci/actions-usage.sh` counts Silviu's private repositories only; `ci/hooks/pre-push` (enabled with `git config core.hooksPath ci/hooks`) runs it before every push to `main` and refuses it at 98% of their budget (Silviu, 14 Nov 2026). Silviu does nothing by hand for CI.
- Never weaken, skip, `#[ignore]` or delete a test to make a build pass. If a test seems wrong, explain why and ask. CI enforces this for gate tests (T0.2).
- Never invent API shapes, crate APIs, CLI flags or provider fields. Check the crate's docs.rs page, the provider's official documentation or the recorded fixtures. If you cannot verify something, say so.
- Keep security-critical code (`delego-policy`, `delego-tools` dispatcher, `delego-ledger`, `delego-win`, and `delego-package`, which decides what code is installed: ADR-030) simple and readable: small functions, explicit types, no clever generics or macros, comments that state the invariant being protected. Every change to them is reviewed by an independent reviewer: an agent that did not write the change and starts without the author's context, following `docs/review/security-review.md`. The author verifies each finding, fixes what is real with a test, and records the review in the milestone; Silviu reads a short summary (Silviu, 27 Nov 2026, in place of reviewing them himself). Before any public release a professional security review comes on top.
- When behaviour or a decision changes, update the relevant doc in the same change.
- A capability seen in another product (ADR-031) starts as an idea in `docs/ideas.md`, with the fields its preamble lists, and is built from public sources and our own requirements, then tested against those requirements, never for parity with the other product.
- Rules are enforced by tests, lints, `cargo deny` and CI, never only by the goodwill of the tool writing the code. If a rule can only be followed voluntarily, propose a check that enforces it.

## Rules that must never be broken

- No `unsafe` outside `crates/delego-win`. Each `unsafe` block there has a `// SAFETY:` comment.
- No network access (outbound requests or listening sockets) outside `delego-models`, `delego-tools` (adapters) and `delego-mcp`.
- No external effect outside the Tool Dispatcher or the Model Gateway. No convenience shortcuts, including in tests of production code paths.
- No consequential action without a durable operation intent committed first.
- No approval used for anything except the exact digest it was given for, and only once.
- No approval decision completed by the WebView alone; release builds confirm it outside the WebView (ADR-012).
- No blind retry after an ambiguous side effect: mark it `UNKNOWN` and reconcile.
- No provider wire types outside adapter modules in `delego-models`.
- No dependency on a model vendor's SDK, and no feature that works with only one vendor's models (ADR-027). Vendor and product names (Anthropic, OpenAI, DeepSeek, Qwen, Ollama, LM Studio, …) appear only in `crates/delego-models`, configuration examples, fixtures and documentation; a connector's own service name (GitHub, …) appears only in that connector's module in `delego-tools` (ADR-027 amendment, 13 Nov 2026).
- No code, test or build step that requires a particular AI coding tool.
- No source code, decompiled binary, or leaked or non-public material of another product used as input, and no text, prompt, interface or asset copied from one; product names never in code, skills or prompts (ADR-031).
- No secrets in model context, logs, SQLite, the WebView or test fixtures.
- No hard-coded model names; they come from configuration.
- No silent fallback to another provider or model.
- No new dependency without an entry in `docs/dependencies.md` (purpose, licence, security relevance, update policy) and a passing `cargo deny check`.
- No test-support code (`delego-testkit`, failpoints, `dev-approvals`, `dev-fakes`) in a release build.
- The WebView gets no filesystem, shell, HTTP or opener plugin permissions.
- Never hold a database transaction open across a network call.

## Stop and ask Silviu when

- a task would change an accepted ADR or a rule above;
- a security rule seems to block the task;
- documentation and observed behaviour of a crate or provider disagree;
- a test is flaky (especially recovery tests);
- you would need to add a dependency with a licence outside the allow-list in `deny.toml` (exceptions: ADR-029);
- you are unsure. Asking is cheaper than rework.

## Commands

Exact commands, recorded at T0.9 and kept current. Prerequisites and explanations: `README.md`.

```text
rustup toolchain install                       # the toolchain pinned in rust-toolchain.toml
cargo build --workspace
cargo run -p delego-engine -- --role core --data-dir target/delego-data   # Core; it starts its worker
cargo run -p delego-engine -- --role ctl --data-dir target/delego-data health   # also: task submit|brief <file>, run list, run show|watch|cancel|check <id>, run answer <id> <step> <text>, run export <id> <folder> (M7 T7.10: its proof, outside the data folder), approval list, grant list|revoke <id> (M5 T5.17), events verify <run> [--head <bundle>] (M7 T7.10: also against a bundle's head), artifact list|show <id>, passage show <source> <n>, watchlist show|set [<kind>:<id>...], relations show run|artifact|document <id> (M7 T7.13: at most two steps away, 50 at most)
cargo run -p delego-engine -- --role restore --data-dir <empty folder> --from <backup folder>   # M7 T7.4: only into a folder with no database and no Core; checks every file first
# providers (T2.8): provider add <id> --protocol <family> --base-url <url> --auth none|bearer|x-api-key [--credential delego/provider/<name>] [--locality LOCAL|LAN|REMOTE];
#   provider list | show <id> | models <id> | test <id> <model> | enable <id> | disable <id> | remove <id> (M5 T5.20: for good, its key deleted) | resume <id> (M7 T7.4: after save-key.ps1, the runs waiting for its key go on); model enable <provider> <model> [--context-window N] (M5 T5.5);
#   model qualify <provider> <model> [--runs N] [--pause-ms MS]   (T2.9: live, 90 calls without --runs; a full one stopped by a quota continues with the next call)
# documents and skills (T2.16): document add <file> [--class PUBLIC|INTERNAL|CONFIDENTIAL] | list | read-again <id> (M10 T10.7: .pdf, .docx and .xlsx too, read by the contained reader beside the engine: `cargo build -p delego-reader`); inbox add <file> (T3.9); skill import <folder> | list | enable <digest>; tool list (T3.7) | disable <id>; tool enable <id> needs --features dev-approvals (M5 T5.13); skill write <file> | trial <file> (M5 T5.13, Agent Studio)
# data policy: data-policy show | set <CLASS> [LOCAL] [LAN] [REMOTE]   (none: nowhere; SECRET never)
#   (M5 T5.16: provider add, account add and a data-policy set that widens a class need --features dev-approvals;
#    release builds complete them in the desktop's native confirmation)
# accounts (T4.2): account add <name> --connector <id> --destination <d> | list | show <id> | remove <id> | resume <id> (M5 T5.1: after save-key.ps1, the runs waiting for it go on)
# tool servers (M5 T5.11): toolserver add <name> <https-url> | list | refresh <id> | remove <id> | review <id> <tool> approve --class R1|R2|R3 --digest <hex> [--description <text>] | review <id> <tool> refuse
#   (add and approve need --features dev-approvals; release builds complete them in the desktop's native confirmation)
#   (its token: "Enter the token…" in the desktop, or save-key.ps1 -Target delego/account/<name>; never on a command line)
# sources (M9 T9.7): source add <name> --account <id> --folder <path> --class PUBLIC|INTERNAL|CONFIDENTIAL [--branch <name>, main when none] needs --features dev-approvals
#   (release builds add one in the desktop's native confirmation); source list | show <id> | sync <id> | remove <id>
#   (a development Core reads the repository's address from DELEGO_DEV_REPOSITORY_API; a routine file with "sync_source_id" and no agent syncs that source at each firing)
# routines (M5 T5.9): routine add <file> | update <id> <file> | list | show <id> | disable <id>; routine enable <id> <version> needs --features dev-approvals
# plans (M6 T6.1): plan add <file> | update <id> <file> | list | show <id> | detail <run> (M6 T6.5: its notes, issues, moves) | stop <run> | retry <run> <step> | items <id> <version> --sync <sync> (M9 T9.8: what a fan-out from that sync is given); plan run <id> <version> [--sync <sync>] needs --features dev-approvals
#   plan propose <run> [--provider <p> --model <m>] (M6 T6.7: saves a planning agent's run's proposal as a draft; --model-script <file> with dev-fakes)
#   (release builds start a plan in the desktop's native confirmation, M6 T6.5; events verify <plan-run> checks a plan run's own chain)
#   (release builds enable in the desktop's native confirmation; a development Core reads a test clock from <data-dir>\dev-clock;
#    "inbox": "NEW" in the file: each firing names the inbox files new since it last looked, no task when none is, M5 T5.10)
# backups (M7 T7.3): backup now [--to <folder outside the data folder>] | list | verify <folder>
#   (a development Core reads the backups' time from <data-dir>\dev-backup-clock)
# keys (M7 T7.4): key list (every provider's key and account's token by name: STORED, MISSING or UNREADABLE on this computer)
# retention (M7 T7.9): retention show | set 30|90|365|never (how long a run's content is kept after it ends; logs 30 days)
# diagnostics (M7 T7.11): diagnostics [--to <file>] (facts and error kinds; never a log line, key, token, content or path) | database check (PRAGMA integrity_check; exit 1 on a problem)
#   (a development Core reads the sweep's time from <data-dir>\dev-retention-clock)
# update packages (M7 T7.7): package check <file> (no Core needed; exit 1 and the reason when refused)
# updates (M7 T7.8): update show (the version Core runs, the key it trusts, the package it checked, how the last update ended);
#   an update is installed only from the desktop (Settings -> Engine -> Updates), through the Windows open dialog and the native confirmation
# knowledge (M8 T8.4): knowledge entities | entity <id> | relations [--entity <id>] | relation <id> | schemas (read only; nothing secret; another workspace's ids not found)
#   (M8 T8.5) knowledge schema add <file> | schema enable <digest>; knowledge preview <document> [<map file>] (what an import makes and refuses);
#   knowledge import <document> <map file> needs --features dev-approvals (release builds import in the desktop's native confirmation); a map file is {"maps":[{"from":{"column","kind"},"to":{...},"relation"}]}
#   (M8 T8.7) knowledge entities [--kind <k>] [--offset N] (500 a page) | review (what waits: proposals, looks, merge proposals; M9 T9.12: and the documents a run said state no relation) | related --document <source> | --run <run>
#   | decision confirm <ids...> | decision look <ids...> --newer <version>... | decision correct <id> --kind <k> --from <e> --to <e> (M9 T9.8: confirm, look and correct also [--newer <version>...] [--removed <removal>...], as review shows them) | decision merge --kept <e> --merged <e> [--proposal <id>] (Core's preview and digest; writes nothing)
#   | reject <id> | merge-undo <merged> | merge-reject <proposal>; confirm <ids...> | look <ids...> --newer <version>... (the newer versions review shows; M9 T9.8: --removed <removal>... too, also for confirm and correct) | correct <id> <kind> <from> <to> | merge <kept> <merged> [--proposal <id>] need --features dev-approvals
#   (release builds complete them in the desktop's native confirmation, Library -> Knowledge)
#   (M8 T8.8) runs read the entity layer through graph.neighbours and graph.impact (R1); the first-party skill impact-analysis answers from Core's chain; run check refuses any difference
# memory (M5 T5.7): memory list | reject <id> | from-note <plan-run> <n> (M6 T6.8: a step's observation, proposed); memory keep <id> [--expires-days N] | correct <id> <statement> [--expires-days N] (M9 T9.8: each [--newer <version>...] [--removed <removal>...], as list shows them) need --features dev-approvals
#   (release builds keep and correct in the desktop's native confirmation, M5 T5.8)
# agents (M5 T5.3): agent list | show <id> | add <name> --skill <id> [--role <r>] [--purpose <p>] [--tools a,b] [--provider <p> --model <m>]
#   [--model-calls N --tool-calls N --total-tokens N --max-output-tokens N --model-attempts N] | update <id> [same, --all-tools, --clear-model] | retire <id>
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p delego-engine --features dev-approvals,dev-fakes,failpoints   # e2e through ctl and the recovery gates (development build; also clippy with these features)
bash ci/recovery-suite.sh 20                     # the recovery suite 20 times in a row (M1 gate; since M5 T5.19 with two runs in flight; since M5 T5.9 gate Q14; since M7 T7.5 a migration behind a backup, Q16)
bash ci/actions-usage.sh                         # this month's Actions usage of all private repos vs the free $12 (exit 2 at 98%)
git config core.hooksPath ci/hooks               # once per clone: the pre-push budget check for pushes to main
bash ci/network-suite.sh 20                      # socket tests (fake servers, TLS, engine over HTTP, contract suite) 20 times in a row
bash ci/ui-suite.sh 20                           # gates Q12 and Q8 (approvals), answering an agent (T3.6b) and adding a document through the Windows file dialog (T3.7) and W1 from the window only (T3.9), stray typing in the native confirmation (T4.1), an account added and removed (T4.2), W2 from a report's page (T4.6) a provider and a wider data rule confirmed natively (T5.16), and W3 from the window with its CSV copy saved through the Windows save dialog (T5.6) a standing permission made and revoked (T5.17), a tool server added, its tool reviewed and the server removed (T5.12), a fact kept, corrected and rejected in Library → Memory (T5.8), a weekly routine made and enabled in Workflows that fires on the inbox's new file with the test clock (T5.10), a tool disabled and enabled again in the catalogue and a skill written in Agent Studio, tried, enabled and its agent given work (T5.13), a plan with its coordinator written in Workflows and run from the native confirmation (M6 T6.5), a plan changed into its next version in Workflows (M7 T7.2), Settings → Engine's diagnostics with the database checked and the file saved through the Windows save dialog (M7 T7.11), the tray icon's count of an approval, the window closed to the tray and brought back by a second start (M7 T7.12), a table's relations imported in Library → Knowledge (M8 T8.5), proposals confirmed in batches, corrected, merged and looked at again there (M8 T8.7), a source added, synced and removed in Connections → Sources with its changed table imported again and a plan started over what the sync changed (M9 T9.9) and a routine that syncs it made there, enabled and fired (M9 T9.13), a denial and a stopped plan recorded as the window's own (M9 T9.10) with the real desktop window 20 times in a row (opens the window; needs Node; leave keyboard and mouse alone while it runs, as `ci/check-all.sh` runs the same tests)
cargo test -p delego-models --test contract      # Q13 provider contract suite: the same scenarios on every protocol family
cargo test -p delego-models --test conformance   # the qualification scenarios against fake servers (T2.9)
cargo test -p delego-tools --test repository     # the repository connector's contract against its fake (T4.3); its read side for a sync: W6's syncs, its hostile repository, rate limits, refusals (M9 T9.6)
cargo test -p delego-engine --features dev-approvals,dev-fakes --test w2   # W2 through ctl on the fake repository (T4.4)
cargo test -p delego-engine --features dev-approvals,dev-fakes --test w3   # W3 through ctl on the fake server of every protocol family (M5 T5.5)
cargo test -p delego-engine --features dev-approvals,dev-fakes --test w4   # W4 through ctl: fan-out, coordinator, Editor's merge, Courier's publication on the fake repository, every protocol family (M6 T6.9)
cargo test -p delego-engine --features dev-approvals,dev-fakes --test security   # Q9, Q17 and, in development builds, Q4, Q5, Q6 (T4.5)
cargo test -p delego-engine --features dev-approvals,dev-fakes --test grants   # a standing grant made with an approval, used, revoked (M5 T5.17)
cargo test -p delego-engine --features dev-approvals,dev-fakes --test concurrency   # several runs at once: a long call delays no other run, at most four at once (M5 T5.19)
cargo test -p delego-engine --features dev-approvals,dev-fakes --test memory   # curated memory: proposed, kept, told to a W1 run and listed in its manifest (M5 T5.7)
cargo test -p delego-engine --features dev-approvals,dev-fakes --test routines   # routines: checked when written, read-only only, held when the agent changes, paused (M5 T5.9)
cargo test -p delego-engine --features dev-approvals,dev-fakes --test plans   # plans: checked when written, steps once in order, inputs as exact versions, limits shared, wait, retry, stop (M6 T6.1)
cargo test -p delego-engine --features dev-approvals,dev-fakes --test fan_out   # fan-out: one task per item, at most 3 at once, merge takes each item's output, only failed items retried, R3 refused (M6 T6.6)
cargo test -p delego-engine --features dev-approvals,dev-fakes --test proposals   # plans proposed by an agent: saved by the person as a draft, refused from a run that could read (M6 T6.7)
cargo test -p delego-engine --features dev-approvals,dev-fakes --test catalogue   # a disabled tool refused for every new call, also in a running task; enabled again (M5 T5.13)
cargo test -p delego-engine --features dev-approvals,dev-fakes --test studio   # a skill written from a template: enabled only after its trial passed; an agent uses it (M5 T5.13)
cargo test -p delego-engine --features dev-approvals,dev-fakes,failpoints --test recovery q14_   # gate Q14 with Core's test clock (M5 T5.9)
cargo test -p delego-engine --features dev-approvals,dev-fakes,failpoints --test backup   # backups (M7 T7.3, gate Q15's part): in flight, verify, no secret, the content lock, cut off, 7 kept
cargo test -p delego-engine --features dev-approvals,dev-fakes,failpoints --test migration   # migrations behind a backup (M7 T7.5, gate Q16's part): as M6 left it, a failed migration, a full disk, an older Delego
cargo test -p delego-engine --features dev-approvals,dev-fakes,failpoints --test retention   # retention (M7 T7.9): 91 days gone, 89 kept, a running run never swept, a backup waited for, never, a sweep cut off, logs
cargo test -p delego-ledger --test retention     # what a run's content is, R3 receipts kept, tombstones that verify, plan notes, the rule (M7 T7.9)
cargo test -p delego-ledger --test knowledge      # the entity layer's records (M8 T8.4, gate Q25's part): no tier rises by itself, sources and classes, nothing secret, another workspace never, merges undone, needs a look, schemas checked
cargo test -p delego-engine --test knowledge      # the entity layer read through ctl (M8 T8.4): as recorded, a merged entity as the one kept, another workspace's ids not found
cargo test -p delego-ledger --test csv            # the CSV reader (M8 T8.5): quotes, commas and line breaks in cells, a formula as text, a BOM, CR/LF, a malformed quote refused
cargo test -p delego-ledger --test knowledge_import   # the import by code (M8 T8.5, gate Q26's part): W5's imports equal the truth's SOURCE relations, twice makes nothing new, refusals, a new version's changes, 10 sources with a row of each document, the latest version only, a look per document, the header, the inbox tainted, mixed alphabets
cargo test -p delego-engine --features dev-approvals,dev-fakes --test knowledge_import   # the import through ctl (M8 T8.5): a schema added and enabled, previewed, imported as previewed, refused whole
cargo test -p delego-ledger --test knowledge_propose   # proposals (M8 T8.6, gate Q25's part): only on passages the run's read tools returned, one wrong proposal records nothing, ends exist or proposed together, INFERRED and tainted, the same operation once, a merge only proposed and answered alike whether the person merged the two, a known relation proposed again, a name per run, a read that did not succeed, a SECRET or another workspace's run, sent again after a schema change, a refusal within 500 characters; a document said to state no relation only once read whole, and when it leaves the list (M9 T9.12)
cargo test -p delego-engine --features dev-approvals,dev-fakes --test knowledge_propose   # W5's proposals through ctl on every protocol family (M8 T8.6): equal to the truth's prose relations, all INFERRED; incident 0163 gains nothing, its CONFIDENTIAL contract never read
cargo test -p delego-ledger --test knowledge_review   # the person's decisions (M8 T8.7, gate Q25's part): names confirmed with their relation, a CONFIRMED one beside a SOURCE one, a look per document, only where one is needed, merge proposals decided by the person and already one, Related's groups bounded
cargo test -p delego-engine --features dev-approvals,dev-fakes --test knowledge_decide   # the review through ctl (M8 T8.7): previews and digests, a batch confirmed, a rejection, a correction, merges, Related, a new version looked at
cargo test -p delego-ledger --test knowledge_graph   # the entity layer as a graph (M8 T8.8, gates Q25 and Q26's part): neighbours up to 3 steps, 50 with more, within the reader's class and workspace, through merges; the chain of impact in the schema's directions, INFERRED apart, looks marked, gaps, too large refused, never from an entity known only from proposals; 3 steps on 10,000 entities and 50,000 relations in at most 200 ms
cargo test -p delego-engine --test impact          # W5's 84 impact questions as real runs of impact-analysis (M8 T8.8, gates Q26 and Q25): W5's end state made as a person makes it, each answer exactly the truth's (Jaccard 1.0) and its run check clean; an INTERNAL run given nothing only CONFIDENTIAL documents hold; INFERRED moved into a chain caught; a summary that leaves an entity out or names another caught, and a start only a rejected proposal holds (M9 T9.1)
cargo test -p delego-engine --features dev-approvals,dev-fakes --test w5   # W5 end to end through ctl on every protocol family (M8 T8.9, gates Q25 and Q26): the tables imported, the Cartographer fanned out over the documents, a scripted person confirming in batches, the second versions' looks caught, the merge, the truth's end state, the Analyst's 84 answers exact
cargo test -p delego-testkit --test w5_fixtures  # W5's synthetic company (M8 T8.3): every relation rests on a row or passage that says it, the imports give the SOURCE relations, every labelled answer follows from the truth
cargo test -p delego-engine --features dev-approvals,dev-fakes --test w6   # W6 end to end through ctl on every protocol family (M9 T9.10, gates Q27 and Q28): each step of the change set synced and its marks equal to the truth, the Cartographer fanned out over the sync, a scripted person deciding, a document that states nothing holding no plan (M9 T9.12), the hostile document gaining nothing, the hostile files and answers ending as ADR-036 says; prints each change's time to its mark and each sync's requests (with --nocapture)
cargo test -p delego-testkit --test w6_fixtures  # W6, W5 kept fresh (M9 T9.4): what each sync reads, makes and marks follows from the change and from W5's truth; the hostile repository's files and answers end as ADR-036 says
cargo test -p delego-testkit --test w7_fixtures  # W7, W5 as PDF, Word and Excel files (M10 T10.4): what a reading of each must give follows from its source and from W5; every relation rests on a part; no name, path or key inside a file; the odd, damaged and hostile files built by code are what they say
cargo test -p delego-win contained              # the reader's containment (M10 T10.5, gate Q30's part): a program that means harm (examples/reader_tries.rs, built with these tests; after a change of it build it first when naming only --lib) reaches nothing, brings nothing along, leaves nothing; no layer missing; ended by its limits
cargo test -p delego-reader                     # the reader (M10 T10.5, T10.6, gates Q29 and Q30): W7's files exactly as their truth, what each format hides, hostile and broken files, and the reader started as Delego starts it
cargo test -p delego-domain --test reading      # what the reader answers is checked whole or not taken (M10 T10.5)
cargo test -p delego-engine --features dev-approvals,dev-fakes --test read_files   # PDF, Word and Excel files through ctl (M10 T10.7, gate Q29's part): added, refused, from the inbox into a run that cites a page, backed up, restored, read again; builds the reader beside the engine
cargo test -p delego-tools --test documents      # a file taken as a document (M10 T10.7): once, with its reading, or not at all
cargo test -p delego-retrieval                  # passages and their places, words a line cuts found whole (M10 T10.7)
cargo test -p delego-engine --test reader       # Core deletes a container a reading left behind when it starts (M10 T10.5)
cargo test -p delego-ledger --test sync_sources   # sources that sync, in the ledger (M9 T9.5, gates Q27 and Q28's part): a sync recorded before it reads, one at a time, the last state only from a complete one, each file whole or absent, removals and returns, hostile names, no overlap, rate limits and accounts waited for; a routine's version that syncs, its firing beginning the sync with it, an account removed ending its syncs (M9 T9.7)
cargo test -p delego-engine --features dev-approvals,dev-fakes,failpoints --test sources   # sources through ctl on the fake repository (M9 T9.7, gates Q27 and Q28's part): added, synced, changed, a file back, again, refused, rate limits and tokens, removed, cut off, a folder gone after a cut-off, one at a time, nothing sent once a sync must stop, the token nowhere else; a routine that syncs, a missed firing, its overlap, held once its source is removed
cargo test -p delego-ledger --test relations     # the relationship view's records (M7 T7.13): each relation from its record, SECRET and another workspace left out, 50 and more, each event once, 200 ms on 10,000 runs
cargo test -p delego-engine --features dev-approvals,dev-fakes --test relations   # the relationship view through ctl (M7 T7.13): a W1 run's relations from the run, its output and its document; a secret run refused
cargo test -p delego-engine --features dev-approvals,dev-fakes --test diagnostics   # diagnostics (M7 T7.11): no test token, confidential document, model answer or path in the file; a damaged stored file named; a database corrupted on purpose
cargo run -p delego-bundle --bin delego-verify -- <bundle folder>   # M7 T7.10: checks a run bundle with nothing else of Delego (docs/bundle.md); exit 1 and the first problem when it does not verify
cargo test -p delego-bundle                      # run bundles (M7 T7.10, gate Q21's part): written and verified, each change at its first broken item, the verifier from a folder with no data folder
cargo test -p delego-engine --features dev-approvals,dev-fakes --test bundle   # run bundles through ctl (M7 T7.10): verified copied elsewhere, changed, a plan step's, before a retention sweep, --head
cargo test -p delego-engine --features dev-approvals,dev-fakes,failpoints --test restore   # restore (M7 T7.4, gate Q15's part): an empty folder only, a changed byte refused, a pending approval and a run in flight recover, a new model segment
cargo test -p delego-engine --features dev-approvals,dev-fakes --test toolservers   # tool servers added, reviewed, refreshed, removed against the fake MCP server (M5 T5.11)
cargo test -p delego-mcp --test client          # the MCP client against its fake server, both eras (M5 T5.11)
cargo test -p delego-tools --test mcp           # MCP tools through the dispatcher: class from the review, the public-read grant, a changed tool, a cut-off call (M5 T5.11)
cargo test -p delego-engine --test skill_evals   # the first-party skills' evals as real runs against a scripted model (evidence-report T2.15, extract-table M5 T5.4, plan-proposal M6 T6.7, merge-reports M6 T6.9 as a plan step given its inputs, propose-relations M8 T8.6 with W5's schema enabled, impact-analysis M8 T8.8 on W5's inventories)
bash ci/package.sh                               # M7 T7.6: the NSIS installer (target/release/bundle/nsis/Delego_<version>_x64-setup.exe) and what it installs where; NSIS downloaded once into target/.tauri, SHA-256 checked
powershell -NoProfile -ExecutionPolicy Bypass -File ci\package-install-test.ps1   # installs it into target\package-test, starts it on a test data folder, uninstalls; on Silviu's computer only with his yes
cargo test -p delego-architecture-tests --test package   # the package's configuration: one version, NSIS for the current user, Tauri's template with one change (M7 T7.6)
bash ci/sign-package.sh                          # M7 T7.7: signs target/release/bundle/nsis/Delego_<version>.delego-package with the key in Credential Manager (delego/signing/release), then the release engine checks it; after ci/package.sh
# The clean-machine workflow (M7 T7.14, gates Q15, Q16 and Q21's bundle), on GitHub's fresh Windows runners, by hand and only for a gate:
#   gh workflow run clean-machine --ref main -f release=<draft release's tag>   (the draft holds N's and N+1's signed packages and delego-verify.exe)
powershell -NoProfile -ExecutionPolicy Bypass -File ci\clean-machine\job-update.ps1 -Programs target\release -Work <empty folder> -Out <empty folder> -Quiet   # job 1 rehearsed on a release build: installs nothing, drives the real window, stops before the update
powershell -NoProfile -ExecutionPolicy Bypass -File ci\clean-machine\job-restore.ps1 -Programs target\release -Verifier target\release\delego-verify.exe -From <job 1's -Out> -Work <empty folder> -SameComputer   # job 2 rehearsed on the same computer
node ci/clean-machine/fake-model.mjs --port 47321 --control <folder> --log <file>   # the workflow's fake model on 127.0.0.1
cargo test -p delego-package                     # the update package check (M7 T7.7): a good package accepted; another key, a changed byte, not newer, another product, a signature over another manifest refused
cargo test -p delego-engine --features dev-approvals,dev-fakes --test package   # ctl package check with the test key (M7 T7.7)
cargo test -p delego-engine --features dev-approvals,dev-fakes,failpoints --test update   # updates from a file (M7 T7.8, gate Q16's part): refusals reach the window, the path up to the installer's start, a restart on a newer build
# The release key (M7 T7.7): cargo run -p delego-signer --release -- key show prints its public half; key generate made it once and never replaces it
bash ci/test-crypto-build.sh && bash ci/crypto-build.sh   # M10 T10.1: how the build's cryptography library was made (its package's NASM objects, or this computer's NASM); refuses another library, and settings of the compiler Delego does not make; `build --release -p delego-engine` in ci/package.sh
cargo deny check
cargo audit
bash ci/test-check-gate-tests.sh
bash ci/check-gate-tests.sh <base-commit> HEAD   # gate tests not removed or ignored
bash ci/test-scan-fixtures-for-secrets.sh && bash ci/scan-fixtures-for-secrets.sh fixtures
node tools/fixture-recorder/selftest.mjs         # recorder self-test against a fake server on 127.0.0.1
# Recording real fixtures: Silviu stores his key once (save-key.ps1 asks for it in a console without showing it;
#   an agent opens that console for him with Start-Process, never in its own shell, and never reads the key);
# agents never see, type or log a key. With the key stored, an agent may run the recording:
# tools\fixture-recorder\record-with-stored-key.ps1 -Target delego/provider/<name> -BaseUrl <url> -Provider <name> -Model <id> -Attempts 4
# Live check of one endpoint (opt-in, never in CI; key from Credential Manager, never printed):
cargo run -p delego-models --example live_check -- <family> <base-url> <model> <credential> [stream-usage]
DELEGO_BLESS_SCHEMAS=1 cargo test -p delego-protocol --test schemas   # only after changing a message type
cargo +nightly-2026-11-01 fuzz run sse_parser -- -max_total_time=120   # in fuzz/ (also frame_decoder); optional, needs that nightly and cargo-fuzz 0.13.2.
#   In apps/reader (M10 T10.6): cargo run --example fuzz_seeds once (W7's files, as the target takes them), then
#   cargo +nightly-2026-11-01 fuzz run office -- -max_total_time=120 -max_len=150000   (the reader of Word and Excel files), or fuzz run pdf -- -max_total_time=120 -max_len=60000 -rss_limit_mb=3000   (PDFs)
#   On Windows the ASan runtime must be on PATH, e.g. <VS BuildTools>\VC\Tools\MSVC\<version>\bin\Hostx64\x64 (clang_rt.asan_dynamic-x86_64.dll);
#   `--sanitizer none` does not link with MSVC (unresolved __sancov_pcs).
# desktop, run in apps/desktop (Node 24.20.0, as in CI):
npm ci
npm run typecheck
npm test                             # M6 T6.10: the fast tests of the rendering rules (vitest, jsdom; no window)
npm audit --audit-level=moderate
npm run tauri build -- --no-bundle   # release exe: target/release/delego-desktop.exe; no installer (ci/package.sh makes it)
npm run tauri dev                    # development window with hot reload
```

Windows-only tests (named pipes, process identity) use `#[cfg(windows)]`. CI runs on `windows-latest`.

## Communication

- Code, comments, commit messages and docs: English.
- Explanations and questions to Silviu: Romanian by default, unless he writes in another language.
- Explain why before how. Report problems plainly; do not hide failures behind partial success.
