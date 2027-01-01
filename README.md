# Delego

*Delego* (Latin: "I delegate"). A local-first Windows desktop platform where AI agents do work under the authority you grant — with the model you choose, hosted or local — and every consequential action leaves a durable, verifiable record.

Delego depends on no single model vendor and no single AI coding tool (ADR-027). Any provider that speaks one of its protocol families can be used, including only a local model, and the repository's instructions for AI assistants are tool-neutral (`AGENTS.md`).

**Status:** architecture baseline v0.3.1 (1 November 2026). Milestone M0 (foundations) and M1 (durable core) done on 1 November 2026: the ledger, policy, tool dispatcher, run engine, Core with its supervised worker, and `ctl`, proven by the M1 gates (recovery with real processes, approval durability, completion, cancellation, pipe security, event chain), with fake tools and a scripted model. Next: M2 (model gateway and the first real workload, W1), with real providers from at least two protocol families. No user interface beyond `ctl` yet.

## Documents

| File | Contents |
| --- | --- |
| `AGENTS.md` | Instructions for any AI coding assistant (the only source) |
| `CLAUDE.md` | One-line pointer to `AGENTS.md` for Claude Code |
| `docs/architecture.md` | Canonical architecture |
| `docs/security.md` | Threat model, policy, named pipes, data residency |
| `docs/model-gateway.md` | Any-model design: protocol families, local models, qualification |
| `docs/decisions.md` | Architecture Decision Records |
| `docs/quality-gates.md` | Pass/fail gates per milestone |
| `docs/milestones/` | Task lists: M0, M1 (done), M2 (current) |
| `docs/ideas.md` | Proposals not yet accepted |
| `docs/dependencies.md` | Every dependency with purpose and licence |
| `docs/sources.md` | Sources checked and when, and facts still to verify |
| `config/providers.example.toml` | Example model provider configuration |
| `crates/`, `apps/` | The Rust workspace: 18 library crates, `delego-engine` (`apps/engine`) and the Tauri shell (`apps/desktop`) |
| `tests/architecture/` | Architecture rules enforced as tests (gates Q7, Q20) |
| `schemas/` | Generated JSON Schemas (do not edit by hand) |
| `ci/`, `.github/workflows/` | Gate-test protection script and the Windows CI workflow |
| `fuzz/`, `tools/` | Standalone fuzz targets and helper tools, outside the product build |

## Stack

Rust (Tokio) · Tauri 2 + React/TypeScript · SQLite (WAL) · Windows named pipes · provider-neutral model gateway over three wire-protocol families (Messages-style, Responses-style, Chat Completions-style), no vendor SDKs · Agent Skills-compatible skills · MCP via the official Rust SDK, behind Delego's own types.

## Build

Windows 11 x64 only (ADR-004); reading PDF, Word and Excel files needs 22H2 with the update of September 2023, or later (`docs/sources.md`). The same commands, kept current, are in `AGENTS.md` under "Commands".

### Prerequisites

| Tool | Version used | Notes |
| --- | --- | --- |
| Git | 2.54 | `.gitattributes` stores text with LF line endings |
| rustup | 1.29 | `rust-toolchain.toml` pins Rust 1.99.1 with rustfmt and clippy; `rustup toolchain install` in the repository installs exactly that |
| Visual Studio Build Tools 2022 | 17.14 | Workload "Desktop development with C++" (MSVC compiler and Windows SDK) for the `x86_64-pc-windows-msvc` target and Tauri |
| Node.js | 24.20.0 | Desktop app only; CI uses the same version |
| WebView2 Runtime | 156 | Part of Windows 11 |
| cargo-deny, cargo-audit | 0.20.2, 0.22.2 | Supply-chain checks; same versions as CI |
| nightly Rust + cargo-fuzz | — | Optional, only to run the fuzz targets (`fuzz/`, `apps/reader/fuzz/`) |

Install the supply-chain tools once:

```bash
cargo install --locked cargo-deny --version 0.20.2
```

```bash
cargo install --locked cargo-audit --version 0.22.2
```

### Build and test

The build folder (`target/`) grows with every build and test run; it holds only what a build makes again. Debug builds keep file and line information only (`debug = "line-tables-only"` in `Cargo.toml`, 20 Nov 2026), which keeps test binaries small. When the disk fills, delete `target/debug` and `target/release` (or run `cargo clean`); the next build makes them again.

From the repository root:

```bash
rustup toolchain install
```

```bash
cargo build --workspace
```

```bash
cargo test --workspace
```

Before every commit, every check must pass. One script runs them all (the same as CI) and stops at the first failure:

```bash
bash ci/check-all.sh
```

After changing an IPC message type, regenerate the committed schemas and review the diff:

```bash
DELEGO_BLESS_SCHEMAS=1 cargo test -p delego-protocol --test schemas
```

### Run the engine

One binary, three roles (ADR-002): Core (long-lived; it starts and supervises its worker), the worker, and `ctl`, a command-line client to Core. A fourth, `restore`, only fills an empty data folder from a backup (below). Start Core:

```bash
cargo run -p delego-engine -- --role core --data-dir target/delego-data
```

Then, from another terminal:

```bash
cargo run -p delego-engine -- --role ctl --data-dir target/delego-data health
```

Other `ctl` commands: `task submit <file.json>`, `task brief <file.json>` (what Core would make of the task, without creating it), `run show <id>`, `run watch <id>`, `run cancel <id>`, `run answer <id> <step> <text>` (the answer to the question a run waits on; `run show` gives the step), `watchlist show`, `watchlist set [<kind>:<id> ...]` (what the app keeps in view), `document list`, `inbox add <file>` (a file a run reads with `inbox.read`; its text stays unverified), `tool list` (the tool catalogue with each tool's use), `approval list`, `events verify <run id>`. `grant list` and `grant revoke <id>` show and withdraw standing grants (M5 T5.17). `toolserver list`, `toolserver refresh <id>`, `toolserver remove <id>` and `toolserver review <id> <tool> refuse` look after MCP tool servers (M5 T5.11); `toolserver add <name> <https-url>` and `toolserver review <id> <tool> approve --class R1|R2|R3 --digest <hex>` only in development builds. `approval decide <id> approve|deny [--grant-days 7|30|90]` exists only in development builds (`--features dev-approvals`); release builds complete approvals, and the grants made with them, in a native confirmation (ADR-012, M3). Until providers arrive (M2) a run can only use a model script, in a development build with `--features dev-fakes` (see `apps/engine/tests/e2e.rs` for a task file). Without `--data-dir`, data goes to `%LOCALAPPDATA%\Delego`; logs are JSON lines in `<data dir>/logs/<role>-YYYY-MM-DD.log`, one file per UTC day, deleted 30 days after their day (M7 T7.9), unless `--log-dir` says otherwise.

### Run the desktop app

From `apps/desktop`:

```bash
npm ci
```

```bash
npm run tauri dev
```

A provider's key is entered in the app, never typed into its window: Connections → Models → "Enter the key…" on the provider opens the Windows credential prompt, and the shell stores what is typed there in Windows Credential Manager (T3.8).

A release executable without an installer, at `target/release/delego-desktop.exe`:

```bash
npm run tauri build -- --no-bundle
```

### Build the installer

From the repository's root (M7 T7.6):

```bash
bash ci/package.sh
```

It builds the engine, the reader and the desktop in release, with no test-support feature, and makes `target/release/bundle/nsis/Delego_<version>_x64-setup.exe`. Then it prints what the installer puts where:
- the desktop, the engine, `delego-reader.exe` (M10 T10.7: it opens PDF, Word and Excel files, closed in by Windows) and `delego-verify.exe` (M7 T7.10), into `%LOCALAPPDATA%\Programs\Delego` by default;
- for the current user, with no administrator;
- never into a data folder.

A copy of `delego-verify.exe` is also left beside the installer, for whoever checks a task's proof without installing Delego.

The first time, it downloads NSIS 3.13 and Tauri's NSIS plugin into `target/.tauri` and checks their SHA-256 (`docs/dependencies.md`); after that it needs no network. Windows warns about an unknown publisher on the first install until packages carry an Authenticode signature (ADR-030, before a public release).

The installer's end-to-end test installs the package into `target\package-test`, starts it on a test data folder, uninstalls it and checks that the data folder is unchanged. It refuses to run where Delego is already installed for this user:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File ci\package-install-test.ps1
```

Installing for real: run the installer and keep its folder. Uninstalling (Settings → Apps → Installed apps → Delego) removes the programs and leaves the data folder, `%LOCALAPPDATA%\Delego`, as it is.

### Check a task's proof

A task's proof (a run bundle, M7 T7.10) is exported from its page ("Export proof…") or with `ctl run export <run> <folder>`, into a folder outside the data folder. Anyone can check it with nothing else of Delego:

```powershell
delego-verify.exe <bundle folder>
```

It prints "The bundle verifies." or the first thing that does not. `docs/bundle.md` gives the same check by hand, with any SHA-256 tool and RFC 8785. `ctl events verify <run> --head <bundle>` checks that the database still holds what the bundle recorded.

### Sign the update package

An update package is one file, `Delego_<version>.delego-package`: the installer and a manifest naming the product, the version and the installer's size and SHA-256, signed with Delego's own Ed25519 key (ADR-030, M7 T7.7). A Delego accepts a package only if its signature verifies with the public key compiled into it, it names Delego, it is newer than the running version, and the installer is byte for byte the one the manifest names. After `bash ci/package.sh`:

```bash
bash ci/sign-package.sh
```

It signs `target/release/bundle/nsis/Delego_<version>.delego-package` with the key stored in Windows Credential Manager as `delego/signing/release`, then has the release engine check it (it is refused only as not newer than itself). It signs only an installer that `ci/package.sh` passed: that script records the installer's SHA-256 beside it (`<installer>.checked`) once every check passed, and the signer refuses any other bytes. A signature cannot be withdrawn, so nothing else is ever signed. `ctl package check <file>` checks any package against the running build. Development builds trust a test key whose seed is in the source, never the release key.

**Delego's signing key.** `cargo run -p delego-signer --release -- key generate` made it once, on Silviu's computer (8 Dec 2026). Its public half is `RELEASE_PUBLIC_KEY_HEX` in `crates/delego-package/src/lib.rs`; its private half was never shown, printed or written to a file, and `key generate` never replaces it. `key show` prints the public half of the stored key.

**Losing the key.** If the stored key is lost (Windows reinstalled, the credential deleted, another computer):
- copies of Delego already installed accept no new package, since no other key can sign one they trust;
- the next version must then be installed by hand, by running its installer, and carries the new key's public half;
- the key is not in any backup: Delego's backups (T7.3) never hold a key, and Credential Manager keeps it on this computer only.

Rotating the key, with a package signed by the old key that names the new one, is a later decision.

### Install an update

Delego installs an update only from a file you bring (ADR-030, M7 T7.8); it downloads nothing. In Settings → Engine → Updates, choose "Install an update from a file…" and pick the `.delego-package` file in the Windows dialog. Delego copies it into `<data dir>\updates` and checks the copy: signed with Delego's key, naming Delego, newer than the running version, the installer exactly as the manifest names it. A package it refuses is not installed, and the window says why.

The Windows confirmation, outside the window, then shows the running version and the new one, the installer's size and SHA-256, and what happens. On yes:
1. Work in progress pauses: Core's worker stops, then Delego makes a backup (`BEFORE_UPDATE` in `ctl backup list`).
2. Core stops.
3. The installer runs silently for the current user, and Delego starts again by itself on the same data folder.
4. Core migrates behind its own backup and recovers: work in progress continues, and approvals waiting for you stay waiting for the same actions. An approval whose tool changed in the new version says it needs a new approval and why.

The next start records how the update ended (`ctl update show`, and Settings). If the installer did not finish, Delego does not start again by itself: open it, and it says so; nothing of your work is lost, and the backup made first is kept. To go back to the version before an update, restore the backup made before it (below); Delego then says that how the update ended is not known in that workspace (`RESTORED`). If Delego was started by another program that keeps it from starting the installer on its own, nothing is installed and the window says so: open Delego from the Start menu and install the update again.

Type check and audit the frontend:

```bash
npm run typecheck && npm audit --audit-level=moderate
```

### Back up and restore

Core backs up its data folder every day and keeps the last 7 in `<data dir>\backups` (M7 T7.3). Settings → Engine → Backups makes one now ("Back up now"), or in a folder you choose ("Back up to…"; one there holds the documents in clear), and checks one again ("Verify"). From the command line: `ctl backup now [--to <folder>]`, `ctl backup list`, `ctl backup verify <folder>`. A backup never holds a key or a token: those stay in Windows Credential Manager on the computer where they were entered.

To restore (M7 T7.4), start from an empty data folder; a restore never overwrites a workspace.

- **In the window.** Start the desktop app on an empty data folder, for example on a new computer, or with `--data-dir <empty folder>`. The window opens on Welcome and starts no engine. Choose "Restore from a backup…" and pick the backup's folder (named `delego-backup-…`) in the Windows dialog.
- **From the command line**, with no Core running on that folder:

  ```bash
  cargo run -p delego-engine -- --role restore --data-dir <empty folder> --from <backup folder>
  ```

  It prints one JSON line naming the backup restored, or says why it refused and exits 1. Then start Core on that folder as usual.

Either way, every file of the backup is checked against its manifest before anything is copied, and a backup that does not verify is refused. Core then starts as after a crash: work in flight is recovered, an approval still waits for its exact action, and every history is checked against the backup's. Then enter the keys and tokens again:
- in the window, Settings → Keys and tokens lists what is missing, and "Enter the key…" resumes the tasks that waited for it;
- without the window, store the key with `save-key.ps1 -Target delego/provider/<name>`, then run `ctl provider resume <id>` (`ctl key list` shows what is missing).

A task whose model provider kept state that only the old computer can open goes on in a new model segment, and its page says so.

**After an update** (M7 T7.5). When a newer Delego starts on a database an older one left, Core backs it up before migrating it, in `<data dir>\backups` (`ctl backup list` shows it as `BEFORE_MIGRATION`). If that backup cannot be made, for example on a full disk, Core does not start and the window says why. An older Delego refuses a database a newer one migrated, and its message names the backup to restore, as above, to go back.

### Diagnostics

When something goes wrong, Settings → Engine → Diagnostics shows what runs and since when, the database's schema and size, stored files found missing or changed, backups, retention, and the warnings and errors of the last 7 days by kind (M7 T7.11). "Check the database" runs SQLite's integrity check. "Save diagnostics…" writes all of it to a file you choose, to give whoever helps. Without the window: `ctl diagnostics [--to <file>]` and `ctl database check`. The file never holds a log line, a key, a token, a document, task content or a folder's path.

### Record provider fixtures (manual)

`tools/fixture-recorder/record.mjs` records real exchanges with a model endpoint into `fixtures/providers/<protocol>/<provider>/<scenario>/` (M0 T0.10). It needs only Node. The key is never written to any file, and the recorder stops if a response would put it into a fixture. Retryable errors (429, 5xx) are retried with a pause and kept as fixtures of their own.

The key is stored once in Windows Credential Manager. `save-key.ps1` opens a window that asks for it without showing it:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools\fixture-recorder\save-key.ps1 -Target delego/provider/gemini
```

The recording then reads the key from there, for the recorder process only:

```powershell
tools\fixture-recorder\record-with-stored-key.ps1 -Target delego/provider/gemini -BaseUrl https://generativelanguage.googleapis.com/v1beta/openai -Provider gemini -Model gemini-3.8-flash -DelayMs 8000 -Attempts 4 -BackoffMs 20000 -TimeoutMs 180000
```

Check the result before committing, and remove the stored key when it is no longer needed:

```bash
bash ci/scan-fixtures-for-secrets.sh fixtures
```

```bash
cmdkey /delete:delego/provider/gemini
```
