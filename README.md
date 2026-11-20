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

Windows 11 x64 only (ADR-004). The same commands, kept current, are in `AGENTS.md` under "Commands".

### Prerequisites

| Tool | Version used | Notes |
| --- | --- | --- |
| Git | 2.54 | `.gitattributes` stores text with LF line endings |
| rustup | 1.29 | `rust-toolchain.toml` pins Rust 1.99.1 with rustfmt and clippy; `rustup toolchain install` in the repository installs exactly that |
| Visual Studio Build Tools 2022 | 17.14 | Workload "Desktop development with C++" (MSVC compiler and Windows SDK) for the `x86_64-pc-windows-msvc` target and Tauri |
| Node.js | 24.20.0 | Desktop app only; CI uses the same version |
| WebView2 Runtime | 156 | Part of Windows 11 |
| cargo-deny, cargo-audit | 0.20.2, 0.22.2 | Supply-chain checks; same versions as CI |
| nightly Rust + cargo-fuzz | — | Optional, only to run `fuzz/` |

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

One binary, three roles (ADR-002): Core (long-lived; it starts and supervises its worker), the worker, and `ctl`, a command-line client to Core. Start Core:

```bash
cargo run -p delego-engine -- --role core --data-dir target/delego-data
```

Then, from another terminal:

```bash
cargo run -p delego-engine -- --role ctl --data-dir target/delego-data health
```

Other `ctl` commands: `task submit <file.json>`, `task brief <file.json>` (what Core would make of the task, without creating it), `run show <id>`, `run watch <id>`, `run cancel <id>`, `run answer <id> <step> <text>` (the answer to the question a run waits on; `run show` gives the step), `watchlist show`, `watchlist set [<kind>:<id> ...]` (what the app keeps in view), `document list`, `inbox add <file>` (a file a run reads with `inbox.read`; its text stays unverified), `tool list` (the tool catalogue with each tool's use), `approval list`, `events verify <run id>`. `grant list` and `grant revoke <id>` show and withdraw standing grants (M5 T5.17). `toolserver list`, `toolserver refresh <id>`, `toolserver remove <id>` and `toolserver review <id> <tool> refuse` look after MCP tool servers (M5 T5.11); `toolserver add <name> <https-url>` and `toolserver review <id> <tool> approve --class R1|R2|R3 --digest <hex>` only in development builds. `approval decide <id> approve|deny [--grant-days 7|30|90]` exists only in development builds (`--features dev-approvals`); release builds complete approvals, and the grants made with them, in a native confirmation (ADR-012, M3). Until providers arrive (M2) a run can only use a model script, in a development build with `--features dev-fakes` (see `apps/engine/tests/e2e.rs` for a task file). Without `--data-dir`, data goes to `%LOCALAPPDATA%\Delego`; logs are JSON lines in `<data dir>/logs/<role>.log` unless `--log-dir` says otherwise.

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

Type check and audit the frontend:

```bash
npm run typecheck && npm audit --audit-level=moderate
```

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
