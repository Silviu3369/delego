# Delego — Architecture Decision Records

Version: 0.3.1 · 1 November 2026

This register replaces the numbering in v0.2 and in the arc42 draft. Numbers here are canonical.

How to change a decision: edit the ADR in place, set its status, and add a dated line under **History**. A new decision gets the next free number. Code that contradicts an accepted ADR is a bug in either the code or the ADR; resolve which before merging.

Statuses: **Accepted** · **Proposed** (decision pending, with the trigger that will decide it) · **Open** · **Superseded**.

| # | Title | Status |
| --- | --- | --- |
| 001 | Product form: installed desktop application | Accepted |
| 002 | Process model: Desktop + engine with core and worker roles | Accepted |
| 003 | State ownership: Delego ledger is authoritative | Accepted |
| 004 | Host OS: Windows 11 x64 | Accepted |
| 005 | Core language: Rust | Accepted |
| 006 | Execution engine: Delego-owned | Accepted |
| 007 | Desktop framework: Tauri 2.x + React/TypeScript | Accepted |
| 008 | Frontend holds no authority | Accepted |
| 009 | IPC: hardened Windows named pipes | Accepted |
| 010 | Storage: SQLite WAL + content-addressed files | Accepted |
| 011 | Policy: one decision contract, enforced at every boundary | Accepted |
| 012 | Approvals: digest-bound, expiring, consumed once | Accepted |
| 013 | Skills: Agent Skills content + Delego manifest | Accepted |
| 014 | MCP: one connector mechanism, via rmcp | Accepted |
| 015 | Model gateway: protocol families + qualification | Accepted |
| 016 | Local models first-class; workspace data residency | Accepted |
| 017 | Memory: curated only | Accepted |
| 018 | Sandbox: no host code execution in the pilot | Accepted |
| 019 | Routines create ordinary tasks | Accepted |
| 020 | Relationship graph is a projection | Accepted |
| 021 | Credential storage backend | Accepted |
| 022 | OAuth redirect for native app | Proposed |
| 023 | `unsafe` confinement and dependency policy | Accepted |
| 024 | Threat boundary: same-user malware out of scope | Accepted |
| 025 | Distribution licence | Open |
| 026 | Product name: Delego | Accepted (trademark check pending) |
| 027 | Vendor independence: no single model vendor or AI coding tool | Accepted |
| 028 | Containment of local MCP servers | Proposed |
| 029 | Licence exceptions for transitive dependencies | Accepted |
| 030 | Update mechanism | Accepted |
| 031 | Capability intake from public sources | Accepted |
| 032 | Command Center as an agent platform; watchlist instead of a fixed layout | Accepted |
| 033 | An operation that waits for its account | Accepted |
| 034 | Plans: agents that work together under a plan Core runs | Accepted |
| 035 | The entity layer: an organization's entities and relations, in three tiers | Accepted |

---

## ADR-001 — Product form

**Decision.** Delego is an installed Windows desktop application. There is no browser-based product surface and no localhost web API.
**Why.** Removes the whole class of attacks from websites against a local HTTP port (CSRF, DNS rebinding, CORS mistakes) and gives access to OS credential storage, notifications and process control.
**Consequences.** Packaging, signing and updates are our problem. Remote access to Delego is not possible in the pilot.
**Alternatives.** Browser UI on loopback (rejected: attack surface); Electron (rejected in ADR-007).

## ADR-002 — Process model

**Decision.** Two binaries: `Delego.exe` (Tauri shell + UI) and `delego-engine.exe` with roles `core`, `worker` and `ctl`. Core and worker always run as separate processes.
**Why.** The worker survives UI closure; a crashing worker cannot take Core down; one engine binary is simpler to sign and update than two.
**Consequences.** Core supervises the worker. The desktop starts Core if needed. `ctl` gives tests and diagnostics a client without the UI.
**Alternatives.** One process (rejected: UI crash stops runs); three binaries (v0.2; rejected: more packaging for no isolation gain).

## ADR-003 — State ownership

**Decision.** The SQLite ledger and relational state are the only source of truth for runs, operations, approvals and outcomes. No framework checkpoint is authoritative.
**Consequences.** UI and logs are projections. Recovery logic reads only the ledger. Events are hash-chained per run (`prev_hash`, `architecture.md` §15.1): the record is tamper-evident and exportable for verification, not tamper-proof (ADR-024).
**History.** 1 Nov 2026: hash chain added so that the "verifiable record" promised in the README has a mechanism.

## ADR-004 — Host OS

**Decision.** Windows 11 x64. Windows-specific mechanisms (named pipes, DPAPI or Credential Manager, process identity) are allowed behind interfaces.
**Consequences.** CI runs on Windows. Portability is a later milestone and must not weaken the Windows implementation.

## ADR-005 — Core language

**Decision.** Rust for everything that holds authority: Core, worker, policy, ledger, dispatcher, gateway. TypeScript only for presentation.
**Why (owner's choice, 31 Oct 2026).** Strict compiler, memory safety, native binaries, strong crate boundaries that make dependency rules enforceable, and a stack not shaped around any one AI vendor.
**Known costs.** Delego writes its own HTTP adapters; ADR-015 and ADR-027 require that anyway, so the lack of official vendor SDKs for Rust costs nothing extra. Async Rust is harder to review; mitigated by small crates and simple ownership.
**Review checkpoint.** At the end of M1 the owner reads `delego-policy` and the dispatcher. If they cannot be followed, simplify the code before M2; the language stays.
**Alternatives.** C#/.NET (strong on Windows, official SDKs); Python; TypeScript.
**History.** 31 Oct 2026: accepted by Silviu. 1 Nov 2026: known costs restated under ADR-027.

## ADR-006 — Execution engine

**Decision.** Delego owns its run engine. No LangGraph, Mastra or agent SDK controls durability, tools or approvals.
**Why.** Recovery and authority are the product. Rust has no framework whose recovery semantics we could adopt without the same testing effort.
**Consequences.** Recovery tests (Q1–Q3) are written before the engine is considered correct.

## ADR-007 — Desktop framework

**Decision.** Tauri 2.x (pin an exact stable release at M0), React + TypeScript, WebView2.
**Why.** Rust shell matches the core; small surface; capability system to restrict the WebView; a web UI suits dashboards and graphs.
**Alternatives considered.** Electron (bundles Chromium and Node.js; a second privileged runtime in JavaScript); native Rust GUIs such as egui, Slint or Iced (weaker for dense dashboards and graph views); Dioxus desktop (also renders in a webview, smaller ecosystem).
**Consequences.** Any Tauri major upgrade needs its own ADR.

## ADR-008 — Frontend holds no authority

**Decision.** The WebView renders and requests; it never decides. It gets no secrets, no file system, no shell, no network beyond its own commands.
**Consequences.** Every command is validated in Core as if it came from an attacker (Q8).

## ADR-009 — IPC

**Decision.** Tauri commands between WebView and shell; Windows named pipes between shell or `ctl` and Core; SQLite plus wake-up messages between Core and worker. Pipes use an explicit DACL, reject remote clients and set the first-instance flag. The pipe name has a random per-user component, so other users cannot guess or squat it. The client verifies that the server process runs as the current user (token user SID) before anything else, then its executable (`security.md` §6).
**Why.** No TCP port, no CORS/CSRF layer, OS-enforced access control.
**Consequences.** `delego-win` contains the `unsafe` calls needed for security attributes, process identity and token queries.
**History.** 1 Nov 2026: random pipe-name component (another user could pre-create a name derived only from the SID, which is not secret, and block Core); server identity checked by user SID first, because another user can run the same signed `delego-engine.exe`.

## ADR-010 — Storage

**Decision.** One SQLite database in WAL mode on local disk; managed content-addressed files for artifacts, sources and skills. One writer thread.
**Revisit when.** Multiple hosts, remote workers or measured write contention.

## ADR-011 — Policy

**Decision.** A pure `delego-policy` crate returns Allow / RequireApproval / Deny for a fully resolved action. Enforcement happens at discovery, retrieval, inference, dispatch (twice) and artifact access.

## ADR-012 — Approvals

**Decision.** Approvals bind to the action digest, policy version and expiry, and are consumed atomically with the dispatch transition. Edits create new proposals.
**Confirmation outside the WebView.** The WebView is untrusted (ADR-008), and an "approve" command is a legitimate request, so Core-side validation alone cannot stop a compromised WebView from approving. In release builds an approval decision therefore takes effect only after a native confirmation shown by the Rust shell. Its text comes from Core over the pipe, never from the WebView: action, account, destination, payload or artifact summary, digest prefix and expiry. Windows Hello user-presence verification is an optional addition. The WebView can request a decision; it cannot complete one.
**`ctl`.** `ctl approval decide` exists only in builds with the `dev-approvals` cargo feature, which release builds never enable (same rule as failpoints). Otherwise any process of the user could approve by running the real, signed `ctl`.
**History.** 1 Nov 2026: native confirmation and `dev-approvals` added. 8 Nov 2026 (M3 T3.4): built. `approval.decide` carries the digest the confirmation showed (`confirmed_digest`); Core records an approval only from the desktop executable and only for that exact digest (security.md §5.3).
**Amendment (Silviu, 15 Nov 2026; M5 T5.16, external audit F2).** The native confirmation also completes three changes, because each one widens where workspace data may go:
- adding a provider: its endpoint, locality and authentication;
- widening the data policy: a data class allowed to a locality it was not allowed to;
- adding an account: its connector and its destination.

Narrowing and disabling need no confirmation.

Since M5 T5.11 (Silviu, 17 Nov 2026) the same holds for adding a tool server (a new destination for data) and approving one of its tools for use; refusing a tool and removing a server need none. Since 29 Nov 2026 (sixth independent review, Silviu's choice): approving a tool again as another version or class, refusing it, or removing its server ends the standing permissions made for it, and withdraws the approvals still waiting about it; a grant is made from an approval only while the tool is as it was when the action was asked for (seventh independent review, 30 Nov 2026).

Such a change is the person's own request, not an action Core holds, so Core has no record of it to show. Instead:
- The shell shows, in the native dialog, the exact change it will send, and sends it with what the dialog showed (`confirmed`).
- For a data policy, the dialog shows the class's current localities as read from Core.
- Core applies the change only from the desktop executable, and only when `confirmed` equals the change it received.
- A `confirmed` sent by the WebView is refused by the shell.

The WebView can ask for these changes; it cannot complete one. `ctl` makes them only in development builds (`dev-approvals`), as it decides approvals only there.

**Standing grants (Silviu, 15 Nov 2026; M5 T5.17, external audit F4).** A standing grant lets actions run without asking, so it is completed the same way. It is made only together with an approval and in that approval's native confirmation, which names it: the permission in words, its days on the approve button and in the box to tick. Core builds it from the approval's own record; the WebView chooses only its lifetime (7, 30 or 90 days). Revoking narrows and needs no confirmation (`security.md` §5.1).

## ADR-013 — Skills

**Decision.** Agent Skills `SKILL.md` for portable content; `delego.yaml` for enforceable requirements. Risk is derived from requested tools. `allowed-tools` is never a grant. Packages pinned by digest. No script execution in the pilot.

## ADR-014 — MCP

**Decision.** MCP is one connector mechanism, implemented with the official Rust SDK `rmcp` (1.x, exact version pinned). MCP tools go through the dispatcher like every other tool. MCP is not Delego's internal bus, and MCP types never leave `delego-mcp` (ADR-027).
**Introduced.** M5. Containment of local MCP server processes: ADR-028.
**Amended** (Silviu, 14 Nov 2026, M5 T5.0):
- **Version.** `rmcp` 3.x, not 1.x (3.10.0 was published on 12 Nov 2026). The exact version is pinned: the newest release at least two weeks old when T5.11 starts; minor updates once per milestone (`dependencies.md`).
- **Client side only, over Delego's own HTTP client.** `default-features = false` with `client` and `transport-streamable-http-client`, never the `reqwest` backend. `delego-mcp` implements `rmcp`'s `StreamableHttpClient` over Delego's egress client (`security.md` §11), with Delego's own size and time limits.
- **Both eras.** The client speaks the modern revision `2026-07-28` (stateless, per-request `_meta`) and the legacy ones (`initialize`, `Mcp-Session-Id`). Microsoft Learn's server negotiates `2025-06-18`. The era is detected as the specification says (`sources.md`).
- **If that fails.** If `rmcp`'s client cannot run both eras over Delego's client, T5.11 stops and Silviu decides. The alternative is a small client of Delego's own.
- **As taken at T5.11** (Silviu, 17 Nov 2026): `rmcp` =3.9.0, not 3.8.0 (the newest release two weeks old), because 3.9.0 fixes RUSTSEC-2026-0462 and security advisories apply at once (`dependencies.md`). `rmcp` brings the unmaintained `chrono` (RUSTSEC-2026-0543, not a vulnerability), ignored in `deny.toml` with its reason and checked again at every milestone. Its client handles both eras by itself (`ClientLifecycleMode::Auto`).

## ADR-015 — Model gateway

**Decision.** Three protocol-family adapters (`anthropic-messages`, `openai-responses`, `openai-chat`) written directly over HTTP behind one `ProtocolAdapter` interface; providers are configuration; capability profiles plus a qualification suite gate model assignment; no automatic routing; no silent fallback. A capability claim needs the number of qualification runs in `model-gateway.md` §5.2 and is bound to the model's identity, so a changed model behind the same name is requalified.
**Why.** Covers Anthropic, OpenAI, DeepSeek, Qwen, OpenAI-compatible services and local servers with three adapters. OpenAI requires Responses for tool calling on its newest models.
**Details.** `model-gateway.md`.

## ADR-016 — Local models and data residency

**Decision.** Local model servers are first-class providers. Every workspace has a data policy mapping data classes to allowed provider localities. Locality is computed from the resolved endpoint address, on every connection, with system proxies disabled (`security.md` §9, §11).
**Why.** "Use a local model" must be enforceable for confidential work, not a convention.

## ADR-017 — Memory

**Decision.** No automatic permanent memory. Models propose candidates; the user approves. Provenance, supersession and expiry are mandatory.

## ADR-018 — Sandbox

**Decision.** No execution of model-written code on the host in the pilot. A future sandbox is a separate isolated environment chosen by its own ADR.

## ADR-019 — Routines

**Decision.** A routine firing creates an ordinary task with a unique `(routine_version, scheduled_instant)` key. One execution engine for manual and scheduled work.
**As taken at M5 T5.9** (Silviu, 21 Nov 2026, each as recommended): a firing missed while the PC was off or asleep is recorded and skipped, unless the routine declares that its latest missed firing runs once (never all of them); a failed task is not tried again by default, and up to 3 times 15 minutes apart if the routine says so, each a new run of the same task, so still one task per key; enabling is completed in the desktop's native confirmation; a version remembers the agent version the person saw, and after the agent changes the routine stops (needs review) until the person enables it again. Since 28 Nov 2026 (fourth independent review, a narrowing made on M6's branch, Silviu's choice): a version also remembers the tools its task resolves to, and a firing whose task would use others stops the routine the same way. No overlap, read-only only in M5. As built: `architecture.md` §14.

## ADR-020 — Relationship graph

**Decision.** The Second Brain view is a projection over relational records. No graph database unless measured traversals fail an agreed target.

## ADR-021 — Credential storage backend

**Status.** Accepted.
**Decision** (Silviu, 1 Nov 2026, after the M2 T2.1 spike). Credentials live in Windows Credential Manager as generic credentials, written by Delego with `CRED_PERSIST_LOCAL_MACHINE` (never roamed), as UTF-16 text. Resolving retries briefly when a credential is "not found", because a read during a replacement can find it missing. DPAPI encrypts opaque provider state at rest. Secrets longer than 2,560 bytes are decided with ADR-022 (M4).
**Options.** (a) Windows Credential Manager, generic credentials (called directly through `windows-sys` in `delego-win`; the `keyring` crate is not needed); (b) a DPAPI-protected file per credential via `CryptProtectData`.
**Criteria.** Size limits for long tokens, behaviour under concurrent access (the `keyring` docs warn that Windows does not guarantee call ordering across threads), backup and restore behaviour, auditability, simplicity of the `unsafe` surface.
**Fixed regardless.** Both resolve to the user account (ADR-024). Secrets never reach SQLite, logs, the WebView or models.

**Spike results** (`crates/delego-win/src/credentials.rs`, `dpapi.rs`, with tests; Microsoft documentation in `sources.md`):

| Criterion | (a) Credential Manager | (b) DPAPI file |
| --- | --- | --- |
| Who can read it | The same user, in any of their logon sessions on this computer | The same user on this computer (with a roaming profile also on other computers); never `CRYPTPROTECT_LOCAL_MACHINE` |
| Size | At most 2,560 bytes (1,280 UTF-16 characters): enough for API keys, possibly not for long OAuth tokens (M4) | No practical limit (1 MiB tested) |
| Concurrent access | Values are never torn, but **while a credential is replaced, a concurrent read can find it missing** (measured: up to ~40% of reads during 200 back-to-back rewrites, none in one run). Readers must retry briefly on "not found" | Write a new file and rename it atomically: readers see the old or the new value, never nothing |
| Backup and restore | Outside Delego's data directory, so never in a Delego backup; a restore elsewhere means entering the key again (as `architecture.md` §11.4 already says) | Inside the data directory: backups must exclude the files, and a restore on another computer or account cannot decrypt them anyway |
| Auditability and control | Visible in Windows (Control Panel → Credential Manager → Generic credentials): the user can see that a key exists, replace it or delete it without Delego. Keys added by hand there or with `cmdkey` read the same (UTF-16 text) | Opaque files; only Delego can show or change them |
| Roaming | Delego writes `CRED_PERSIST_LOCAL_MACHINE` (never roamed). **Found:** `cmdkey`, which `save-key.ps1` used, wrote the Gemini key as `CRED_PERSIST_ENTERPRISE`, which roams if the account has a roaming profile (otherwise it stays local) | Bound to the user's DPAPI master key |
| `unsafe` surface | `CredReadW`, `CredWriteW`, `CredDeleteW`, `CredFree` | `CryptProtectData`, `CryptUnprotectData`, `LocalFree` (needed anyway for opaque provider state) |
| Integrity | Windows' own | A keyed check over the encrypted data: a changed blob never opens to other data (tested on every byte); a change in a header field DPAPI does not use (its provider id) still opens to the original data |

**Found later (2 and 6 Nov 2026, a test failing about once in 60 runs locally and once in CI).** While other credentials of the same user are being written, a read can return the state from just before a *completed* write of this credential: the old value after a replacement, or nothing after a first write, for 10 to 100 ms; afterwards the new value stays. No write was ever lost (re-read after 0.1, 1 and 3 s). Delego cannot detect such a stale read, so for a moment after the user replaces a key a call may still use the old one and fail with an authentication error; the tests that check a sequence of reads run one at a time (`delego-win`, `delego-secrets`), and clean up their credentials even when they fail.
**Also found:** `save-key.ps1` passes the key to `cmdkey` on its command line, where process-creation auditing can record it. Whatever is decided, the script writes the credential through `CredWrite` instead.
**Amended** (Silviu, 14 Nov 2026, M5 T5.2, from `ideas.md` I-11): every change is confirmed by reading it back.
- **Why.** Measured on 14 Nov 2026 (`docs/milestones/M5-spikes.md` §2, `sources.md`): with several threads or processes changing credentials at once, Windows Credential Manager loses or undoes about one change in 25,000 to 165,000, and a change can become visible only after up to about 70 ms. A write that succeeded may never be visible; a delete that succeeded may leave the credential. With one writer nothing was lost. Other programs can change the user's credentials at any moment, so no Delego write or delete is trusted until it reads back.
- **A write** (`delego_win::credentials::write_confirmed`) is kept only when the credential then reads back as written three times in a row within 250 ms. Otherwise it is written once more and checked again. Still not, it is an error, and the person is told the key was not stored.
- **A delete** (`delete_confirmed`) counts only when the credential then reads as absent. An account's removal therefore says its token is deleted only when it is gone; otherwise the window tells the person to delete it in Credential Manager.
- **Resolving** a credential retries a "not found" for about 250 ms (it was 100 ms).
- **Where.** The desktop's key and token store and `delego-secrets`' delete use it, and `save-key.ps1` does the same in its own C#. The tests use a vault that loses writes, undoes deletes and shows a stale state.

**Recommendation.** (a) for credentials, with a short retry on "not found" when resolving; DPAPI for opaque provider state at rest. Secrets longer than 2,560 bytes (OAuth, M4) are decided with ADR-022.

## ADR-022 — OAuth redirect for native app

**Status.** Proposed. Decided when the first OAuth connector is chosen (M4).
**Options.** Loopback listener on `127.0.0.1` with an ephemeral port, open only during the flow; or a private-use URI scheme via the Tauri deep-link plugin. Both with PKCE `S256` and `state` (RFC 8252, RFC 7636).
**Fixed regardless.** OAuth code lives with the connector adapters in `delego-tools`, one of the three crates allowed to use the network; the network rule covers listening sockets as well as outbound requests. The flow runs in Core.

## ADR-023 — `unsafe` confinement and dependency policy

**Decision.** `unsafe_code = "forbid"` in the workspace lints for every crate except `delego-win`, which keeps each `unsafe` block small and commented with its safety argument. Every dependency is listed in `docs/dependencies.md`; `cargo-deny` and `cargo-audit` run in CI; lockfiles are committed.

## ADR-024 — Threat boundary

**Decision.** The pilot protects against remote content, malicious package *content* (skill text, MCP metadata and output), careless packages, model error, a compromised WebView, other Windows users and network attackers. It does not claim protection against malware running as the same user, administrators or kernel compromise.
**Why.** Windows does not isolate same-user processes; DPAPI and pipe ACLs resolve to the user. Claiming more would make tests pass for the wrong reason.
**Consequence.** A malicious local MCP server *process* runs as the user and is therefore same-user code: out of scope until ADR-028 gives it real containment.
**History.** 1 Nov 2026: clarified; v0.3 listed "malicious packages" as in scope, which contradicted this ADR for local MCP server processes.

## ADR-025 — Distribution licence

**Status.** Open. Needed before any public release or code publication.

## ADR-026 — Product name

**Decision.** Delego (Latin: "I delegate").
**Pending.** BOIP (Benelux) and EUIPO searches in classes 9 and 42; domain and GitHub organisation availability. A web search on 31 Oct 2026 found no AI agent product with this name; a field-service dispatch app with the same name exists in a different category. Avoid the English spelling "Delegate" in marketing because of Yutori's Delegate.
**History.** 31 Oct 2026: chosen by Silviu over Achates.

## ADR-027 — Vendor independence

**Decision.** Delego depends on no single model vendor and no single AI coding tool.

Product:

1. Models are reached only through protocol-family adapters written over HTTP (ADR-015). No vendor SDK crate or package is a dependency; `deny.toml` bans known vendor SDK crates.
2. Vendor-specific behaviour lives only in `delego-models` (adapter modules and namespaced provider options). Domain, policy, ledger, runtime, context, tools, storage and the UI know protocol families and capabilities, never vendors.
3. Workloads, skills and agent definitions declare required **capabilities**, never a vendor or a model name. A workload that can run on only one vendor's models is a defect.
4. A new protocol family is one new module behind the `ProtocolAdapter` interface, plus a fake server and fixtures. Nothing outside `delego-models` changes.
5. Vendor-specific features (prompt caching, server-side state, native citations, …) are optional capabilities: used when the profile says NATIVE, otherwise a vendor-neutral path or an explicit `Unsupported` error. Never a hidden requirement.
6. Open standards Delego uses (MCP, Agent Skills, JSON Schema, RFC 8785) are import or connector formats behind Delego's own types. Replacing one does not touch the core.
7. User data stays in open formats (SQLite, JSON, Markdown, content-addressed files) and can be read and exported without Delego.

Development:

1. `AGENTS.md` is the only source of instructions for AI coding assistants. Tool-specific files (`CLAUDE.md` and any others) only point to it.
2. Every rule is enforced by tool-neutral checks: tests, lints, `cargo deny`, CI. Hooks of one AI tool may help but never replace a check.
3. Code is reviewed by the same standard whichever tool or person wrote it.

**Why.** Owner's requirement (1 Nov 2026): Delego must stay usable, buildable and adaptable if any vendor or tool changes pricing, terms, models or APIs, or disappears.
**Consequences.** Q20 checks the product rules. Delego writes and maintains its own adapters. The M2 gate requires W1 on at least two providers that speak different protocol families.
**History.** 1 Nov 2026: accepted by Silviu. 13 Nov 2026 (M4 T4.0): amended by Silviu for connectors, below.

**Amendment (13 Nov 2026): service names of connectors.** Rule 2 is about model vendors. A connector necessarily names the service it acts on (the first, M4's, writes to a GitHub repository). A connector names its service only inside its own module in `delego-tools` (one module per connector, as provider adapters live in their modules of `delego-models`); everywhere else, the domain, policy, ledger, runtime, UI and skills know a connector by its capability (for example "publish one artifact version to the account's repository") and the account a person added. The architecture test that scans for vendor names is extended to these service names and these modules when the first connector is built (T4.3). Model vendor names stay confined to `delego-models` as before. Built at T4.2, with the first connector's module: `check_service_names_in_sources` accepts a service name only under `crates/delego-tools/src/connectors/`, the connectors' modules and the registry (`mod.rs`) that declares them, which has to name each module.

## ADR-028 — Containment of local MCP servers

**Status.** Proposed. Decided in M5 before the first local MCP server is enabled.
**Problem.** A local MCP server runs as a child process of the user. Without containment it can read Delego's database and files, use the user's DPAPI keys and run the real `delego-engine.exe`. A malicious one is same-user malware (ADR-024).
**Options.** (a) Run each local MCP server in an **AppContainer**, the Windows mechanism that isolates processes of the same user and needs no administrator rights, granting only the capabilities and paths the server needs; (b) treat local MCP servers as trusted-as-user code and allow only reviewed, digest-pinned ones; (c) remote MCP servers only in the pilot.
**Until decided.** Local MCP server processes are out of scope for protection claims; their *output and metadata* are untrusted data and in scope.
**Also watch.** Windows 11's own agent features (agent workspace, separate agent accounts, on-device MCP registry) as possible containment mechanisms; verify their status at M5.

## ADR-029 — Licence exceptions for transitive dependencies

**Status.** Accepted (1 Nov 2026, Silviu).
**Decision.** The five MPL-2.0 crates below are allowed as per-crate exceptions in `deny.toml`, each pinned to its exact version so that an upgrade fails `cargo deny check` and is reviewed again. The global allow-list is unchanged. `libfuzzer-sys` (NCSA) is accepted for the standalone fuzz crates only (`fuzz/` and, since M10 T10.6, `apps/reader/fuzz/`; Silviu, 24 Dec 2026) and must never enter the product graph. Any further licence outside the allow-list is a new decision under this ADR.
**Found at T0.8** (`cargo deny check licenses`, 1 Nov 2026, Tauri 2.12.5 in the graph). Nothing else outside the allow-list:

| Crate | Licence | Pulled in by |
| --- | --- | --- |
| `cssparser` 0.38.0, `cssparser-macros` 0.7.1, `dtoa-short` 0.3.5, `selectors` 0.41.0 (0.37.0 and 0.38.0 until M10 T10.2; the newer versions accepted by Silviu, 25 Dec 2026) | MPL-2.0 | `dom_query` ← `tauri-utils` ← `tauri`, `tauri-build`, `tauri-codegen` (Servo's CSS parser, used by Tauri to process HTML) |
| `option-ext` 0.2.0 | MPL-2.0 | `dirs-sys` ← `dirs` ← Tauri |
| `libfuzzer-sys` 0.4.13 | (MIT OR Apache-2.0) AND NCSA | `fuzz/` only, outside the product workspace (not seen by `cargo deny`) |

`webpki-roots` does not appear (no TLS dependency yet; it is avoided by preferring `rustls-platform-verifier`).
MPL-2.0 is a file-level copyleft: using unmodified MPL files in a differently licensed program is permitted, and distributing the program in executable form carries an obligation to make the MPL source files available and say how to get them. This note is not legal advice; it belongs with ADR-025.
**Recommendation.** Allow such licences only as per-crate exceptions in `deny.toml`, each with a reason, never by widening the global allow-list. Prefer `rustls-platform-verifier` (Windows certificate store, which also works with corporate TLS inspection) over bundled roots.
**Depends on.** ADR-025 (distribution licence).

## ADR-030 — Update mechanism

**Status.** Accepted (Silviu, 7 Dec 2026, M7 T7.0).
**Constraint.** The desktop shell has no network access, so the Tauri updater plugin running in the shell would break the network rule.
**Options.** Updates fetched by the engine through a reviewed adapter; a separate signed updater executable; manual updates only.
**Fixed regardless.** Signed packages verified before install; no update that breaks the Q16 guarantees for active runs and approvals.
**Decision.** Updates come from a file. Delego needs no network for them.
1. **The package.** The developer builds the package of a new version: the installer and a manifest naming the product, the version and the installer's SHA-256. The manifest is signed with Delego's own Ed25519 key. The key is kept in Windows Credential Manager and seen by no one. Its public half is compiled into each build.
2. **The check.** The person chooses the file in Settings. Core copies it into the data folder and checks the copy. It refuses a package that:
   - is unsigned or signed with another key;
   - has a changed byte;
   - names another product;
   - is not newer than the running version.
3. **The install.** The person confirms in the native confirmation (ADR-012). Then, in order:
   - Core records the intent and makes a backup.
   - Core and its worker stop.
   - The shell checks the copy's hash again, starts the installer silently, and exits.
   - The new version migrates behind its own backup and recovers. Runs continue and pending approvals stay pending (Q16).
4. **Not yet.** Looking for updates on the internet waits for a public place to publish them, which needs a public release (ADR-025). It would then be fetched by the engine through a reviewed adapter; the shell stays without network. Microsoft's Authenticode signature (a paid certificate or Azure Artifact Signing) also waits for a public release, since Silviu wants no new expense. Until then, Windows warns about an unknown publisher on the first install.

**Why.** It keeps every network rule as it is and costs nothing. It also tests what matters most for daily use: the package is ours, and no run or approval is lost.
**Consequences.** M7 T7.6 to T7.8 (the installer, the key and the package check, the update), T7.14 (Q16 on a clean Windows runner). The package check decides what code is installed, so it is reviewed independently like the security-critical crates. Losing the key means the next version is installed by hand; rotating it is a later decision.

## ADR-031 — Capability intake from public sources

**Status.** Accepted.
**Decision** (Silviu, 6 Nov 2026). Delego may take a useful capability it sees in other software or AI products and build its own, with a repeatable method inspired by clean-room engineering:

1. **Inputs allowed:** public documentation, public specifications and APIs, normal use of the product within its terms, and our own tests. Each source goes into `sources.md` with its date, paraphrased, quotes short.
2. **Inputs never used:** another product's source code, decompiled or disassembled binaries, leaked or non-public documents or prompts, and probing its terms forbid. No text, prompt, interface or asset is copied.
3. **An idea first:** the capability enters `ideas.md` with the fields its preamble lists: what it does for the user, the sources, requirements written as testable behaviour, the translation through the product contract (§1.1, the non-goals of §1.3, the security model, ADR-027: taken, reshaped or rejected, and why), what Delego already has, the cheapest way to build it (a skill, then a tool, then a connector, then a runtime primitive, the last with its own ADR), and how it will be tested.
4. **Then an ordinary task:** an accepted idea becomes a milestone task like any other. Its requirements become tests and skill evals with negative cases. Nothing is tested for parity with the other product, which cannot be run as an oracle; only against our requirements.
5. **Names stay out of the product:** product and vendor names appear in documentation only, never in code, skills or prompts. The architecture test of ADR-027 checks Rust source and `skills/` (`q20_workspace_vendor_names_only_in_delego_models`).

**Why.** Owner's requirement: Delego evolves from what works elsewhere without reinventing everything and without depending on another product's design or code. Delego already did this for model providers: the adapters were written from public documentation and recorded exchanges (M2 T2.4–T2.6).
**Name.** Capability intake, not clean-room engineering: that is a legal procedure (separate teams, documented isolation) Delego does not run and cannot prove while AI assistants write the code. The method protects by its inputs, by provenance in `sources.md` and by its tests.
**Consequences.** No architecture change. The translation step can reject: a capability that conflicts with the product contract is reshaped or refused. Patents and trademarks are not covered by the method; a lawyer reviews it before any public release (ADR-025). First use: planning M3, with I-2 (plan approvals). Not legal advice.
**History.** 6 Nov 2026: accepted by Silviu.

## ADR-032 — Command Center as an agent platform

**Status.** Accepted.
**Problem.** `architecture.md` §16 listed screens built around runs and said "Fixed responsive layout first; no widget editor in the pilot". Prototyping in M3 (6–8 Nov 2026) showed that a run-centred layout reads as an operations console, and a chat-centred one as a chat assistant; neither shows Delego as what it is: a platform where a person builds agents, gives them tools through skills, assigns them work, supervises it and governs it.
**Decision** (Silviu, 8 Nov 2026). The desktop app follows `ux.md`: the structure Operate (Control room, Work, Workflows), Build (Agents with Skills and Agent Studio, Connections with Models, Tools, Tool servers and Accounts), Knowledge (Library), Govern (Permissions, Activity); work is assigned to agents through a structured form and a brief that Core composes and checks; agents get tools only through their skills, narrowed by the agent and the person's rules, and every tool is a governed object with its effect, origin, review and usage (`ux.md` §5); MCP tool servers appear as connections, remote first, local only after ADR-028; the four voices (person, model text, Core-drawn cards, untrusted content) stay visually distinct and only Core-drawn cards carry actions; personalisation is a watchlist of pinned objects, not a widget editor.
**Consequences.** `architecture.md` §16 now points to `ux.md` and keeps what each place must show. New protocol pieces follow, each its own task with tests (`ux.md` §9): a brief check without starting a task, `RunSummary` with phase and last activity, a link between tasks, watchlist storage, a read-only tool catalogue with usage counts. Agents are app presets in M3 and agent definitions in Core from M5 (`architecture.md` §7). No change to ADR-008, ADR-012 or ADR-014: the WebView still holds no authority, approvals still complete only in the native confirmation, and MCP stays one connector mechanism behind the dispatcher.
**History.** 8 Nov 2026: proposed after Silviu chose the agent-platform direction; accepted the same day, with tools for agents made explicit at his request. Same day, after trying T3.6a: talking to agents (instruct, clarify, answer their questions) added to `ux.md` §4.3a and T3.6b, and words made "clear, still technical" (`ux.md` §2.11).

## ADR-033 — An operation that waits for its account

**Status.** Accepted (Silviu, 14 Nov 2026, M5 T5.1; from `ideas.md` I-10).
**Problem.** When a service refuses an account's token, or the token is not stored at all, the operation fails for good (FAILED). The run ends without its effect. The person must enter a new token and start the work again: a new task and a new approval. The operation state machine of M1 (`architecture.md` §8.3.1) has no way back from DISPATCHING.
**Decision.**
1. **A new non-terminal operation status, `AWAITING_ACCOUNT`.** An operation enters it only from DISPATCHING, when its attempt ends with "the effect certainly did not happen, and the account must be fixed". That is either the token not stored (the credential cannot be read) or the tool saying the service refused the account before writing anything. The tool says so itself, with a failure class of its own (`ToolFailure::Account`); the dispatcher never guesses. For the repository connector that means:
   - 401 (the token was refused: expired or revoked);
   - 403 that is not a rate limit (the token lacks the permission);
   - 404 for a repository the token cannot see.

   The attempt is closed, so a DISPATCHING operation still always has exactly one open attempt, and an `AWAITING_ACCOUNT` one has none.
2. **The run waits with `CONNECTION_REQUIRED`.** Its detail names the operation, the step, the account and the reason (the tool's words, never a secret).
3. **The person's new token starts it again.** "Enter the token…" for that account, or `ctl account resume <id>`, tells Core. In one transaction per run, Core moves the waiting operation back to `PROPOSED` and queues the run. Nothing moves it back on its own: a worker that finds it waiting leaves it waiting.
4. **Authority is decided again.** From `PROPOSED` the policy decides as for any intent: a new approval of the same digest, or a usable standing grant (for a tainted run, one that fixes everything; `security.md` §3). The approval consumed by the first attempt is never used again. The operation keeps its id and idempotency key, so the second attempt goes to the same path.
5. **The account may be gone.** If the account was removed or changed meanwhile, the operation fails with `account_unavailable`. If the run is cancelled, it closes as CANCELLED.
6. **Unchanged.** DISPATCHING is still reached only from `PROPOSED` (the policy allowed it) or `AWAITING_APPROVAL` (an approval was consumed). An ambiguous outcome is still UNKNOWN and reconciled; UNKNOWN never returns to DISPATCHING, and never enters `AWAITING_ACCOUNT`. A refusal met while re-sending an UNKNOWN operation leaves it UNKNOWN. "No blind retry" holds, because `AWAITING_ACCOUNT` is reached only from a definite "nothing happened".

**Consequences.**
- The operation transition table gains four rows: DISPATCHING → `AWAITING_ACCOUNT`, and `AWAITING_ACCOUNT` → `PROPOSED`, FAILED or CANCELLED.
- Migration 0012 rebuilds `operations` for the new status in its CHECK, following SQLite's documented procedure: foreign keys off around the migration's transaction, `PRAGMA foreign_key_check` before the commit.
- The protocol gains `account.resume`.
- The repository connector classifies 401, 403 and 404 as account failures.
- The task page says which account and what to do.
- Tests: the domain table over every pair; ledger, dispatcher and engine tests; W2 through `ctl` with a refused token, then a new one; recovery with the worker killed around the new transitions.

## ADR-034 — Plans: agents that work together under a plan Core runs

**Status.** Accepted (Silviu, 27 Nov 2026, M6 T6.0; from `ideas.md` I-12, I-13 and I-14).
**Problem.** Work that divides (several documents, several questions) is done today as separate tasks that the person starts and hands over one by one (M4: W1, then W2). Agents doing related work do not see what the others did, and nothing stops two of them from writing the same output. Other products solve this with patterns the prompt-injection research warns against: a lead model that decides at run time what runs, agents that message each other, and a shared memory agents write (`ideas.md` I-12 to I-14; `sources.md`, "Agents that work together").
**Decision.**
1. **A plan is a runtime primitive, versioned like an agent.** A plan version names its steps. Each step names:
   - one agent at the version the person saw, and its brief;
   - the outputs it takes from earlier steps, as exact artifact versions;
   - the steps it waits for;
   - the outputs it owns (artifact paths);
   - its checks.

   The plan has limits across its steps: model calls, tokens, rework rounds and a deadline. A change is a new version, a draft. A plan is written by the person (Workflows, or a file through `ctl`). A planning agent may also propose one from the goal, before it reads any untrusted data (M6 T6.7); a proposal is a draft. Core refuses a version in any of these cases:
   - a step could not take its inputs (an input above the step's data class, or a tool its agent does not have);
   - the steps wait for each other in a cycle;
   - two steps that may run at once own the same output;
   - a step uses a coordinated step (waits for it, or takes its output) without waiting for that step's coordinator (independent review, 27 Nov 2026). So a coordinator never checks two steps of which one uses the other.
2. **Core is the conductor.** A plan run creates ordinary tasks, one per step, as routines do (ADR-019). Each task is created with its first run, in the transaction that records the step's start, and only once, also across a crash.
   - A step starts only when the steps it waits for succeeded and its inputs exist as exact artifact versions that passed their checks.
   - No model decides at run time what runs, except the coordinator's choice among ready steps (8).
   - A failed step stops the plan and asks the person.
   - When one of the plan's limits is spent, no further step starts.
3. **Approving a plan** (letting a version run) is completed in the desktop's native confirmation, as enabling a routine is (`security.md` §5.3). The confirmation shows, from Core's record:
   - the steps, each with its agent, its tools and their classes;
   - the model and where its data goes;
   - the limits;
   - which steps may act outside Delego.

   Approving a plan approves no action. Every step's actions go through the policy, its approvals and its grants as today. ADR-012 is unchanged, and the plan approvals of `ideas.md` I-2 (b) stay deferred. Stopping a plan needs no confirmation.
4. **Parallel steps.** At most 3 steps of one plan run at once. The worker drives at most four runs (M5 T5.19), so one is left for the person's other work. Only steps whose tools stay up to R2 may run at the same time. A step that may act outside Delego (R3) never runs while another step of its plan runs.
5. **Owned outputs.** A step's owned outputs are pinned in its run, and the dispatcher refuses an `artifact.write` outside them. Other steps' outputs are read through `artifact.read` (R1, inside the run's workspace and data class), as untrusted data.
6. **The work board** of a plan run is written by Core from the record, never by a model. It lists each step with:
   - its agent and status, and why it waits;
   - its outputs (path, version, SHA-256, data class);
   - its check results;
   - the person's decisions.

   Each step's run gets the board in a context slot of its own, listed in its manifest, within a size limit. An output above the run's class appears only as "an output you may not read".
7. **Notes.** A step may post a typed note through `note.post` (R2, inside Delego): an observation with its passage, a question, or a blocker.
   - A note is bounded in size, signed by its step, and shown to the plan's other steps only as data, in their untrusted slot.
   - A note starts no step, changes no plan and authorises nothing.
   - Notes stay in the plan run's record after it ends, read-only, and are never shown to another plan. They reach later work only as a memory candidate the person keeps (M5 T5.7's rules).
   - Their deletion follows the retention rules of M7.
8. **The coordinator agent** is an ordinary agent with a first-party coordination skill, run as a step of the plan. Its directions are only the seven moves below. Each is a structured tool call that Core validates against the plan before applying it:
   - send a step back for rework, with the issues it found, within the plan's rework rounds;
   - mark an issue resolved or open;
   - ask the person a question;
   - propose a change to the plan, which the person approves;
   - recommend stopping, which Core does at once;
   - choose the next step among those the plan allows and whose inputs are ready;
   - add an item to a fan-out, within its limit.

   It cannot approve an action, add a tool, widen a data class, send anything off the machine or change the plan by itself. Its text reaches other steps only inside a move, as data, under a sentence Delego writes. A new move is an amendment of this ADR. The core crates name these moves in workload-free words (gate Q22).
9. **No messages between agents.** A question for a person goes to the person. No agent writes to another agent, and no agent writes the board or curated memory.
10. **Unchanged.** These stay as they are:
    - the policy, approvals, grants, data classes and localities;
    - taint: every step's run is tainted from its first model answer;
    - the native confirmations of ADR-012;
    - the routine scheduler. In M6 a routine does not start a plan.

**Consequences.**
- **Ledger.** Migrations and a `plans` module in `delego-ledger`: plans, plan versions, plan runs, their steps and notes. Their events go on a plan stream, with one transaction for each move.
- **Engine.** An executor in `apps/engine`, beside the routine scheduler.
- **Runtime and tools.**
  - `delego-runtime` pins a step's owned outputs, and the dispatcher refuses a write outside them.
  - New built-in tools: `artifact.read`, `note.post` and the coordinator's moves.
  - A board slot in `delego-context`.
- **Protocol and desktop.**
  - The protocol gains plan messages.
  - The shell renders the plan's native confirmation, and Q8 covers it.
  - The Workflows place shows plans (`ux.md` §4.5).
- **Fast tests** of the desktop's rendering rules (external audit F8), M6 T6.10.
- **Gates Q23 and Q24** (`quality-gates.md`).
  - Q23, plan recovery: a crash between steps creates each step's task once, and a plan resumes.
  - Q24, team containment: ownership, a hostile note, the coordinator's moves, the board's data-class filter and the limits across steps.
- **Unchanged tests.** The policy tests and Q4 to Q6 still pass unchanged.
- **The gate's workload** is W4 (M6 T6.9).

**History.** 27 Nov 2026: accepted by Silviu, each choice as recommended. M6 started on its own branch while M5's gate waited only for Windows CI and his confirmation of the walkthrough. 28 Nov 2026, after the third independent review (each a narrowing): a plan version also records each step's tools as its task resolves them, with their classes, beside its agent's version; the confirmation (§3) shows those tools, with each step's accounts, their destinations and the version it is handed; a step whose task resolves to other tools when it starts is held, and `plan.start` of that version is refused, as for a changed agent. A step running while its plan waits for the person still moves and posts notes (§7, §8). `artifact.read` (§5) refuses what a coordinated step wrote, until its coordinator succeeded, to a step that does not wait for that coordinator, as the board (§6) hides it. 28 Nov 2026, after the fourth independent review (each a narrowing): a step's recorded tool is also bound by its version, whether it leaves this computer, and the account or server it acts on with that one's destination; once a coordinated step's work is checked, another step reads only the version it recorded; a run's notes, issues and moves are read one run at a time (`plan.run.get`); a failed check is told in Delego's words. 28 Nov 2026, after the fifth independent review (each a narrowing): a step's run started again (rework, its coordinator again, a retry), and a routine's retry, is checked as the first run was, and held on any change; every run pins its tools, and the dispatcher refuses another tool under the same id; a plan run records at most 400 moves and refuses one that changes nothing; `plan.get` and `plan.list` give the latest 20 versions and runs. 29 Nov 2026, after the sixth independent review (each a narrowing): a tool that changed never rewrites an operation that already exists, and a refused call is refused for good; a run started again takes the tools just checked, and one whose task cannot be made now is tried later, not held; a stop is never refused by the move bound; the list of plans names each plan by its summary, and the answers about plans stay within half of one message's limit, a version being at most 256 KiB of steps.

## ADR-035 — The entity layer: an organization's entities and relations, in three tiers

**Status.** Accepted (Silviu, 11 Dec 2026, M8 T8.2; from `ideas.md` I-15's step 1 and his decisions of the same day, M8 T8.0).
**Problem.** Delego answers from documents one run at a time. It keeps no structure of what an organization is made of: which applications run on which server, which processes depend on them, who owns them, which supplier and contract stand behind them. A question such as "if server X fails, which processes and departments are affected, which suppliers and contracts apply, and who is responsible?" needs that structure, several steps deep, with the source of every step. Letting a model "know" the structure would make Delego an oracle: its answers could not be checked, a hostile document could plant a dependency, and a confident mistake would look like a fact. The structure must be evidence, like curated memory (ADR-017): proposed by models, kept by the person, each piece resting on a source a person can open.
**Decision.**
1. **Records, not a database of their own.** Entities, their names and the relations between them are relational records in SQLite, in their workspace, beside the event log. No graph database (ADR-020) unless the measured traversals of `graph.neighbours` (7) miss their target.
   - An **entity** has a kind, a name, the other names it is known by, and the sources that state it.
   - A **relation** joins two entities with a kind. It has a tier (2), the sources it rests on (4), a data class (5), and a status: current, rejected or superseded.
   - Every change is an event on the workspace stream, in the same transaction, as memory's are. So `events verify` covers them.
   - A correction is a new version of the same relation. The old one keeps its text with the status superseded.
   - They are curated records, not a run's content: M7's retention never deletes them, and a backup holds them. The person rejects what is wrong.
2. **Three tiers, and the only ways into each.**
   - **SOURCE** comes only from an import by code of a structured document (3). The person confirms the import in the native confirmation.
   - **INFERRED** comes only from `relation.propose` (6), a model's proposal. It is a hint, never part of a chain of impact (8).
   - **CONFIRMED** comes only from the person, in the native confirmation: a batch of proposals confirmed together, or the person's own correction.
   - A tier never rises by itself. Nothing a model does makes a relation SOURCE or CONFIRMED. Rejecting narrows, so it needs no confirmation, as denying an approval does not.
3. **The import by code.** The person chooses a CSV document of the workspace and a column map: which column names an entity and of which kind, which column names the other end and of which kind, and which relation kind joins them.
   - Core reads that exact document version with no model. Every cell is text; nothing in it is evaluated.
   - A name matches an existing entity of the same kind when the two are equal after Unicode NFC, trimming, counting the spaces between words as one, and Unicode lower case ("ß" and "ss" stay two). Otherwise the import makes a new entity. Two different spellings stay two entities until the person merges them (9).
   - A name is one line of text that shows as written: no control or invisible character, no blank space but spaces between its words, and no mix of letters of the Latin, Cyrillic and Greek alphabets, so two names that read the same are the same name.
   - Only a document's latest version is imported. A document added through the inbox is imported too: the confirmation says so, and every name and relation it states is tainted, as anything derived from it.
   - The native confirmation shows, from Core's record, the document and its version, how many entities and relations the import makes, and the rows it refuses, with their reasons. Its digest binds the document version and the map.
   - Importing a new version of the same document shows what is added, changed and gone, and is confirmed again. A relation the new version no longer states needs a look (10).
4. **What a relation rests on.** Every relation rests on at least one source, and at most 10; when more rows state it, it keeps the newest row of each document that states it, then the newest rows. A source is an exact document version and either a row (SOURCE) or a passage that one of the proposing run's own read tools returned to it (INFERRED), as citations are checked.
   - A CONFIRMED relation keeps the sources of the proposal it was confirmed from, and records when the person confirmed it.
   - A correction rests on the sources of what it corrects, and says the words are the person's.
   - A relation never rests on an artifact, a note or another model's text.
5. **Data classes.** A relation has the highest class of the sources it rests on, and an INFERRED one at least its proposing run's class. Each name of an entity has the class of the source that states it, and a name a run proposed at least that run's class, as for a relation; an entity's name has the lowest class when several sources state it. A run sees a relation only when it is at most the run's own data class, and an entity only through its names at most that class. So a server an INTERNAL inventory names stays visible to an INTERNAL run when a CONFIDENTIAL contract names it too, while the contract's relation does not. Nothing SECRET is ever an entity, a name or a relation. A model's locality is respected as for retrieval (ADR-016).
6. **`relation.propose`** (R2, local), like `memory.propose`. A run proposes an entity, a name, a relation, or a merge of two entities, with the passage each rests on. Core accepts a proposal only when all of these hold:
   - each passage is one the run's own read tools (`workspace.search`, `source.read`, `inbox.read`) returned to it, in a call that succeeded;
   - every kind is in the workspace's enabled knowledge schema (11), and a relation joins the kinds its kind allows;
   - its ends exist and the run may see them, or are proposed in the same call.

   One call may hold several proposals, at most 50. When one is wrong, nothing of the call is recorded, and the answer names each problem by its place in the call. A proposal that repeats a SOURCE or CONFIRMED relation is still recorded, INFERRED, so that the person can confirm the new passage. A proposal from a run that read untrusted content is marked tainted, read from the run's record. The same operation's proposal sent again is the same proposal. A run learns the kinds it may propose from `knowledge.schema` (R1, local), which returns the enabled schema's kinds and nothing else.

   A run may also say that a document states no relation (Silviu, 22 Dec 2026, M9 T9.12): the call names, in `no_relations_in`, documents in which no passage states a relation of the schema's kinds, or that two names are one entity. Core records it only when the run's own read tools returned the whole document to it, the run may read it, it was not removed, and no relation or merge this run proposed rests on it. It is a model's word, not knowledge: it changes no relation, no tier and no look, and no tool reads it. The person sees which documents stayed without proposals, as not verified, until a relation or a merge rests on the document, it has a newer version or is removed, or another schema is enabled. A run of the proposing skill that neither proposes nor says so still fails its check, and so does one that says nothing of a document its task or its plan item names by source id.
7. **`graph.neighbours`** (R1, local). It starts from an entity and returns its relations up to 3 steps away, of the kinds and tiers asked for.
   - At most 50, those nearest first, with `more` when there are more.
   - Only relations at most the run's data class, and of their ends only the names the run may see (5); never SECRET, and only of the run's workspace.
   - Each relation with its tier, its status, whether it needs a look, and its sources named as Delego names documents to models (by file name and version, with the row or passage). A run is told a relation needs a look only for a newer version of its document that it may read, and of that document only the newest such version: each version of a document has its own class (Silviu, 13 Dec 2026, T8.8's independent review).
   - It reads only these records, never the relationship view's records of runs (13).
   - Its target, measured: 3 steps on a generated workspace of 10,000 entities and 50,000 relations in at most 200 ms (ADR-020). Measured with T8.8's code at about 36 ms, each relation's two ends read through their own indexes.
   - An entity is named by its id, by a name the run may see, or by its kind and such a name; one the run may not see answers as one that does not exist. A name that entities of several kinds hold is refused with those of the kinds the run may see, for the model to ask again with one (Silviu, 18 Dec 2026, M9 T9.1).
8. **A chain of impact is computed by code, not by the model.** The knowledge schema says, for each relation kind, in which direction a dependency runs (11). From an entity, Core computes what depends on it over SOURCE and CONFIRMED relations the run may read. That is the affected set. From the schema, Core also computes what an answer reports for the entity and the affected set (a supplier, a contract, a responsible person) and the gaps: the relations the schema expects of an entity in the chain that no SOURCE or CONFIRMED relation gives.
   - The model gets the chain from a fourth tool, `graph.impact` (R1, local; Silviu, 13 Dec 2026, M8 T8.8). From the start, within the run's class and workspace, it answers what is affected (each with its fewest steps), what the answer lists (suppliers, contracts, people responsible) and for which entity, the SOURCE and CONFIRMED relations the chain rests on (each dependency with the end it affects, each marked when it needs a look), the INFERRED relations apart and the gaps. A chain of more than 200 entities, 400 relations or 400 gaps is refused, so the person asks from an entity further down it; so is an answer larger than 128 KiB, which the run's record keeps whole. Each answer is read in one read transaction, as the records were at one instant. No chain starts from an entity the run knows only from proposals, as one a wrong proposal made: none of its names the run may see was imported, and no current relation the run may see joining it is SOURCE or CONFIRMED (a name confirmed with a relation counts through that relation, while it is current). Such a start is refused with its kind and the schema's entity kinds, so the model looks for the entity of another kind (Silviu, 14 Dec 2026, M8 T8.9's live run).
   - The model's answer names its start, explains the chain, lists the INFERRED relations apart as not confirmed, and names the gaps the sources leave.
   - The answer's check by code (`delego-skills`) refuses one whose affected set, reported entities or gaps differ from what Core computes, one whose chain holds an INFERRED relation, or one that names a relation at a tier it does not have. What Core computed is read from the run's own record of its last `graph.impact` answer from that start, and each relation of the chain from the ledger; an answer that leaves a needed look unsaid, or whose affected set is not what its own chain reaches, is refused as well, and so is one whose start the task's question does not name: one of the names the run's `graph.impact` answer gave the start must be in the question as whole words, compared as names are (3) (Silviu, 13 Dec 2026, T8.8's independent review). A question that names several entities is answered from any of them, and the answer says which.
   - The answer's `summary` is the model's own words, shown as such. Its names are checked (Silviu, 18 Dec 2026, M9 T9.1): it names every affected and listed entity, those that share a name each with a mention of its own, and no other known entity except one the question names or an end of a relation kept apart. What it says of them is not. A proposal that writes a known entity's name in another case adds no name to it, for the model or for the check.
   - The check also requires that a chain may start from the answer's start when the check runs, whenever the run was (Silviu, 18 Dec 2026, M9 T9.1). It is computed each time it is asked, under the rules of the build that runs it. No recorded event changes; an answer that was right may fail after the person's later decisions.
   - So a hostile document, or a model's mistake, can add a hint but never an affected process.
9. **Two names of one thing.** Only the person merges two entities, in the native confirmation. A model may propose a merge, never make one. Both records are kept and the merge is an event, so the person can undo it. After a merge, the relations of both are read as those of the one kept. Two entities a current relation joins are not merged: the person first rejects or corrects that relation, which would otherwise join one entity with itself. A row or passage keeps the entity it named: one naming the kept spelling makes a relation of its own, so that after an undo each relation is again on the entity its source named.
10. **A changed source.** A relation records the document version it rests on. When that document gets a newer version than the one it rests on and than the newest one the person was shown when they last looked at it or decided on it, the relation needs a look (derived when it is read, as for memory). Versions are compared by version, never by the computer's clock, and a decision records the newer versions its confirmation showed, so a version added while the confirmation was open still needs a look (M9 T9.8). A SOURCE relation, decided by imports alone, counts each document's versions added after it first rested on that version of it, since an import reads only a document's latest version. Each document counts on its own, so an import of another document clears no look this one owes. It stays in a chain of impact, marked "its source changed since", and the answer must say so. Re-importing the new version, or the person's look, clears it. A proposal nobody has decided yet needs one for any newer version of its document, whenever that was added (Silviu, 20 Dec 2026, M9 T9.5): a run may propose on a version replaced while it worked. A relation resting on a document removed from its source needs a look too (ADR-036, 8). Validity in the world ("valid from, valid until") is not modelled.
11. **Knowledge schemas.** A versioned file declares the entity kinds and the relation kinds. For each relation kind it declares the entity kinds it may join and the direction its dependency runs, or, for a kind that is not a dependency, which end an answer reports for an entity of the chain (8). For each entity kind it declares the relation kinds an entity of it is expected to have, from which Core computes the gaps.
    - It is added and enabled in a workspace like a skill, by its digest. One version is enabled at a time. A record keeps the schema version it was made under.
    - The core crates read kinds as data. No kind of a workload's schema appears in them: gate Q22 is extended with W5's kinds.
12. **Unchanged.**
    - The policy, approvals, grants, data classes, localities and taint.
    - The native confirmations of ADR-012, to whose list of changes (`security.md` §5.3, item 6) two are added: an import, and a batch confirmation or a merge. Each binds the exact set from Core's record, and `ctl` makes them only in development builds.
    - Curated memory (ADR-017): a relation is not a memory item, and runs are told relations only through `graph.neighbours`, as data, never as the person's statement.
13. **Beside the relationship view (ADR-020, M7 T7.13).** The two stay apart. The relationship view projects Delego's own records of runs; these records are the organization's, proposed and confirmed. A document's "Related" list gains one group, the organization's relations that rest on it, and a run's the proposals it made, both within the same bounds. An entity's page shows its relations by tier.
14. **Outside this ADR.** Teams, identities and permissions per source (I-15's step 2). Connectors that sync, embeddings, contradictions across sources, model-written summaries, and a company-wide edition (I-15's step 3 and research items).

**Consequences.**
- **Ledger.** Migration 0035 and a `knowledge` module in `delego-ledger`: schemas, entities, names, relations and their versions. Migration 0036 holds the proposed merges, for the person to decide (9); migration 0037 the person's looks at a relation, per document version (10). Every change is an event on the workspace stream.
- **Tools.** `relation.propose`, `knowledge.schema`, `graph.neighbours` and `graph.impact` among the built-in tools, behind the dispatcher.
- **Skills.** `propose-relations` and `impact-analysis`, first-party, with their checks by code in `delego-skills`.
- **Protocol and desktop.**
  - The protocol gains knowledge messages, and `ctl knowledge …` commands.
  - The shell renders two new native confirmations, an import and a batch, and Q8 covers them.
  - Library gains Knowledge (`ux.md` §4.7).
- **Gates.** Q25 (knowledge provenance) and Q26 (knowledge accuracy), `quality-gates.md`.
- **The gate's workload** is W5 (`architecture.md` §1.5).
- **Unchanged tests.** The policy tests and Q4 to Q6 still pass unchanged.

**History.** 11 Dec 2026: proposed and accepted by Silviu (M8 T8.2), before any of M8's code. He chose, each as recommended: Core computes a chain of impact and the answer's check refuses any difference (8); a relation whose document has a newer version stays in a chain, marked (10); an imported name matches an entity after Unicode NFC, trimming and case folding (3). Later the same day, while W5's company was written (T8.3), Silviu decided that each name of an entity has its source's class, so that a run sees an entity through the names it may see (5). Written with it, as the detail of "Core computes": the schema also declares what an answer reports and which relations an entity is expected to have, so that Core computes a chain's responsible people, suppliers, contracts and gaps as well as its affected set (8, 11). 12 Dec 2026, with T8.4's code and its independent review, Silviu decided, each as recommended: a name a run proposed has at least that run's class, as an INFERRED relation does (5); names match as the code compares them, Unicode lower case rather than full case folding, with the spaces between words counted as one, and a name holds no blank space that could make it read as another (3); two entities a current relation joins are not merged, and a row naming the kept spelling makes a relation of its own (9). 12 Dec 2026, with T8.5's code and its independent review, Silviu decided, each as recommended: a CSV document added through the inbox is imported, the confirmation says so, and every name and relation it states is tainted (3); past 10 sources a relation keeps the newest row of each document that states it before the newest rows (4); a name that mixes letters of the Latin, Cyrillic and Greek alphabets is refused (3). Written with them, as the detail of (10): only a document's latest version is imported, and each document's look counts from when the relation first rested on it. 12 Dec 2026, with T8.6, Silviu decided, each as recommended: a run learns the schema's kinds from a third tool, `knowledge.schema`, read only; a call with one wrong proposal records nothing and names each problem; a proposal that repeats a known relation is still recorded, INFERRED (6). Written with them: a name a run proposes is that run's own statement, so two runs of two classes that propose one name from one passage each record theirs (5). 13 Dec 2026, with T8.7, Silviu decided, each as recommended: a correction changes a relation's kind and its two ends, chosen among the entities Delego records, and when the right entity does not exist the person rejects the proposal (2); the names a run stated from the same document are confirmed with the relation, and the batch's confirmation lists the new entities (2); a relation that needs a look is cleared by "Still holds" in the native confirmation, in batches per document, never by the window alone (10, 12); and (13)'s groups beside "Related" are built with T8.7. Written with them: a correction, and a look, are completed in the native confirmation like a batch, each binding the exact set (12); a merge proposal whose two entities the person already merged is shown as already one and can only be rejected (9). 13 Dec 2026, with T8.8, Silviu decided, as recommended: the model reads the chain Core computes from a fourth tool, `graph.impact`, read only, and explains it; the check by code refuses any difference (8). Written with it: `graph.neighbours` and `graph.impact` name an entity by its id or by a name the run may see, and tell a model an entity's id, kind and visible names only (7, 8). With T8.8's independent review, Silviu decided, each as recommended: an impact answer's start must be named in the task's question by one of its names the run may see (8); a run is told a relation needs a look only for a newer version it may read (7, 10). 14 Dec 2026, with T8.9's live run, Silviu decided, as recommended: no chain of impact starts from an entity the run knows only from proposals (a rejected proposal had made "Label Printing" a PROCESS, and the chain from it said that nothing was affected); one that a CONFIRMED relation joins, as by the person's correction, is a start (8). With T8.9's independent review, Silviu decided, as recommended: a name confirmed with a relation makes a start only through that relation, while it is current, so a wrong proposal confirmed by mistake and then rejected or corrected is no start; an imported name is one always (8). 18 Dec 2026, with M9 T9.1, Silviu decided, each as recommended: an entity named by its name alone is looked up among the schema's kinds, and refused with the kinds when several hold the name (7); the names in an impact answer's summary are checked by code (8); the check of an impact answer applies the start's rule as it is when the check runs, also to older runs (8). 22 Dec 2026, with M9 T9.12, Silviu decided, as recommended: a run may say that a document it read whole states no relation, so that a plan over a sync goes on past a document that states nothing, and the person sees which documents stayed without proposals (6).

## ADR-036 — Sources that sync

**Status.** Accepted (Silviu, 20 Dec 2026, M9 T9.3; from his decisions of 18 Dec 2026, M9 T9.0).
**Problem.** Delego knows a document only when the person adds it, and learns of a change only when the person adds the document again. An organization's documents live somewhere else and change there. So a report, a memory or an impact answer can rest on a version that stopped being true, with nothing to say so. A connector that "keeps things up to date" could be worse than none: a listing cut short could look like a deletion, a hostile repository could choose what Delego reads or where it writes, and a change could silently rewrite what the person had confirmed. A sync must only read, must know what it did not read, and must leave every decision to the person.
**Decision.**
1. **A source** is one folder of one branch of the repository of one account the person added. It has a name and one data class, PUBLIC, INTERNAL or CONFIDENTIAL, which the person chooses; there is no default.
   - Every file of the source has that class. A folder with another class is another source. The folder may be the repository's root.
   - Two active sources of one repository never overlap, on any branch and through any account (Silviu): the folder of one may not be the folder of the other, lie inside it or hold it. The refusal names the source it overlaps. So a file has one class and shows once in a search.
   - The folder, branch, account and class never change. The person removes the source and adds another.
   - Adding one is completed in the native confirmation, which names the account, the repository, the branch, the folder and the class, and says that the first sync follows. Nothing is sent before it.
   - In the database a source is a `sync_sources` row. The table `sources` has held document versions since M2 and keeps its name.
2. **Core syncs, and only reads** (Silviu). Core reads through the connector's module, as it already does when it looks at a tool server the person adds (M5 T5.11). A sync has no agent, no run, no model call and no operation.
   - The read side of the connector can send only `GET`: it has no way to build another method, and its contract test sees every request.
   - No tool starts a sync, names a source or chooses a folder, so no model can. Only the person does, or a routine the person enabled.
   - Its intent is durable: a `syncs` row is committed before the first request, and closed with what the sync did. Core closes one it finds open at its start as incomplete.
   - "No external effect outside the Tool Dispatcher or the Model Gateway" stands: a sync has none.
3. **What a sync reads,** one request after another, following no redirect:
   1. the branch, with `If-None-Match` when the last sync was complete. When it is unchanged (304), the sync ends there: one request, which costs nothing of the hourly limit;
   2. the repository, whose numeric id must be the one the first sync recorded. Another repository under the same name is refused;
   3. from the head commit's tree, one level at a time, the source's folder. Its name is compared with the entries and never put in an address. When the last sync was complete and the folder's tree id is the same, nothing in it changed;
   4. the folder's tree, recursively;
   5. the bytes of each file whose blob id differs from the one kept. The id of a file read and then skipped for its text is kept too, so it is not read again while it stays the same.

   Everything after the first request is read from the commit it named, so a branch that moves during a sync is caught by the next one. Of the commit Delego keeps its id, not its message or author. An id an answer gives is put in an address only when it is 40 lowercase hexadecimal digits.
4. **A listing that is not whole changes nothing.** A tree marked `truncated`, or one above the source's limits, ends the sync before any file is read or marked. An absence counts as a removal only in a whole listing.
   - The limits: 10,000 entries in the folder, its folders counted too, 1,000 files kept, 1 MiB a file (as in the inbox), 64 MiB in all. ADR-037 (11) raises the last two once Delego reads PDF, Word and Excel files (M10 T10.7).
5. **What is kept** (ADR-037 adds `.pdf`, `.docx` and `.xlsx`, M10 T10.7). A regular file with a `.md`, `.txt`, `.csv` or `.json` name, within the size limit, UTF-8, whose path passes the path rules (`delego-storage::paths`) and holds no invisible character and no backslash. The path rules read a backslash as `/`, so such a name would stand for a path the repository does not have (Silviu).
   - Skipped, and said with the reason: a link, a submodule, a file too large, text that is not UTF-8, a refused name, and both of two paths that differ only in case. Files of other types are only counted.
   - A file that was kept and now would be skipped counts as removed, with that reason. An old version is never left looking current.
   - No name from the repository ever becomes a path on this computer: content is stored by its SHA-256, as every document's is.
6. **What was received is checked.** A file's bytes must give the blob id the tree named (SHA-1 over git's header and the bytes) and have the size it named, or the sync stops and the file stays as it was. A file listed without a size stops it too, before any file is read: the limits of (4) are checked on the listing, and hold only if its sizes are true (Silviu). `ring`, which Delego already has, computes the SHA-1, so no crate is added. The id shows that the bytes are those the listing named, and no more: SHA-1 does not resist a deliberate collision. Delego's own record of a version stays its SHA-256.
7. **Synced documents.** Each kept file is a document with the origin `sync:<source id>/<path in the folder>`, versioned as every document is.
   - It is untrusted, as the inbox is: a run that reads it is tainted, and what is imported from it is tainted.
   - A model is told the source's name and the path in the folder, and nothing of this computer.
   - **Removed.** When its file is gone, the document is marked removed, with the reason. Search no longer finds it, and no run reads it, rests a proposal on it or imports from it. Its versions stay, and the person can open them, so a report or a relation still shows what it rested on. A file that comes back at the same path is the same document again.
   - **Renamed** (Silviu). The old path is removed and the new one is a new document. When both have the same content, Delego says so to the person. It is a hint and changes nothing, because two files may hold the same content.
8. **What rests on them.** A sync marks; the person decides.
   - A relation resting on an older version needs a look, as ADR-035 (10) says.
   - A relation resting on a removed document needs a look too, with the reason "source removed". It stays in a chain of impact, marked, and the person's look, a correction or a rejection clears it. This extends ADR-035 (10).
   - Each removal has an id, and the person's decision on a relation or a memory item records which removals, and which newer versions, it covers: exactly those its confirmation showed (M9 T9.8). A document that comes back and is removed again needs another look, whatever the clock says.
   - A document removed now counts by its removal alone. A newer version nobody looked at counts again when the file is back.
   - A memory item resting on a removed document is in REVIEW, as for a newer version (`architecture.md` §13.2).
   - A CSV imported with a column map keeps the maps of its last confirmed import; an import with other maps replaces them (Silviu, 21 Dec 2026). When a newer version of the CSV comes, by a sync or added by hand, code makes the import's preview with those maps, which waits for the native confirmation. The confirmation names the source and the path and says that Delego cannot vouch for the content.
   - A run that reads a synced document is tainted, and so is every proposal resting on a passage of one, whatever run makes it.
   - **Proposing again** (Silviu, 21 Dec 2026). A plan's fan-out step may take its items from a sync. The person names the sync when the plan starts: its items are the documents that sync added, changed or brought back, not those it removed, one item each, by path. The native confirmation lists them. Each item is recorded as the sync's, never as the plan's own list: its text holds a repository's path, never the person's words. An ended sync's list never changes, so the plan fans out over exactly what the confirmation showed; a document removed since stays listed, and its step finds it removed when it reads it. A sync still running, more documents than the step's `max_items`, or a source whose class is above the step's, is refused with the reason.
   - A document changed and changed back between two syncs was never changed for Delego. With a sync in between it has two newer versions, and its relations need a look.
9. **A sync cut off leaves no half file.** Each file's version, passages, blob id and event are one transaction, after its content is stored. So is each removal. The source's last state (commit, folder tree, the branch's `etag`) is written only by the transaction that closes a complete sync.
   - Until the next sync, a source cut off in the middle holds some files as they are now and the others as they were, and says it is incomplete. The next sync takes no shortcut from an earlier state, even if the branch went back to it: it lists the folder again, and reads only the files whose blob id differs from the one kept.
   - Syncing the same state again makes nothing new.
10. **When.** Once after the source is added, on "Sync now", and by a routine's version that names the source instead of a task. The native confirmation that enables the routine shows the source. At most one sync of a source runs at a time. Delego starts none by itself and tries none again by itself.
11. **Failures.**
    - **A rate limit** (429, or 403 with `retry-after`, with no requests left, or naming a rate limit) ends the sync as incomplete, with the time before which no request is sent: `retry-after`, else `x-ratelimit-reset` when no request is left (`x-ratelimit-remaining` 0), else one minute, doubled at each failure in a row, up to an hour. A time named more than one day ahead is cut to one day, so one wrong header stops nothing for years (Silviu, 20 Dec 2026). Until then "Sync now" and the routine are answered without a request.
    - **The account** (401, another 403, or 404 for the repository): the account waits. Nothing is sent until the person enters a new token (ADR-033). Entering it starts no sync.
    - **Both waits are the account's** (Silviu, 20 Dec 2026): the service limits and refuses a token, not a folder, so every source of the account waits.
    - **The branch is gone** while the repository answers: the sync fails and nothing is marked.
    - **The folder is gone:** at the first sync, the sync fails. Later, in a whole listing, its files are removed, since git keeps no empty folder.
    - **Anything else** (the network, a server error, an answer that cannot be read) ends the sync with its reason.
12. **The account** (Silviu). A source may use any account of this connector, also one whose token may write: what a sync sends is decided by the code (2), not by the token. The window recommends a token that may only read ("Contents: read") for a repository Delego only reads. When the account is removed, its sources no longer sync and say why.
13. **Removing a source** (Silviu) marks its documents removed, as in (7), with the reason "source removed from Delego". Nothing is deleted, here or there. It narrows, so it needs no native confirmation.
14. **Unchanged.**
    - The policy, approvals, grants, data classes, localities and taint.
    - The tiers of ADR-035 and the only ways into each.
    - The native confirmations of ADR-012, to whose list of changes (`security.md` §5.3, item 6) adding a source is added.
    - One egress client, with its rules (`security.md` §11). The connector's module is the only one that names its service (ADR-027).
    - Retention, backup and restore treat synced documents as added ones. A backup holds no token.
15. **Outside this ADR.** Other services, sign-in with OAuth, notifications from the service, PDF and Office files, writing back, permissions per file, and a source read at question time without a copy.

**Consequences.**
- **Ledger.** Migration 0038: `sync_sources`, `sync_accounts` with what an account waits for, `syncs` with what each changed, the blob id and the removals of a synced document, and the removals a decision covers. Every change is an event on the workspace stream.
- **Connector.** A read side in the module that names the service, with its fake repository extended (built at T9.6). `delego-tools` gains `ring` as a direct dependency (aws-lc-rs since M10 T10.1; `dependencies.md`).
- **Core, protocol, desktop.** `source add | list | show | sync | remove` in `ctl`, Connections → Sources, and a routine version that syncs.
- **Gates.** Q27 (sync and freshness) and Q28 (containment); the gate's workload is W6.
- **Unchanged tests.** The policy tests, Q4 to Q6, and Q25 and Q26 still pass unchanged.

**History.** 18 Dec 2026, Silviu decided at T9.0, each as recommended: the source is one folder of a repository on the service W2 uses; it syncs on demand and by a routine; a change marks and the person decides; its content is untrusted; one data class per source, chosen by the person. 20 Dec 2026, at T9.3, each as recommended: Core syncs, outside the dispatcher, and can only read (2); a source may use an account whose token may write (12); a renamed file is a removed document and a new one, with a hint (7); removing a source keeps its documents as removed (13). He accepted the ADR the same day, before any code of a source. The same day, with T9.4, he decided two points W6's hostile repository raised, each as recommended: a name with a backslash is refused (5), and a size other than the listing's stops the sync (6). The same day, with T9.5, he decided two more, each as recommended: sources of one repository never overlap (1), and a proposal made on a version already replaced needs a look (8, ADR-035 (10)). The same day, with T9.6, he decided three more, each as recommended: a time the service names is waited for one day at most, `x-ratelimit-reset` counts only when no request is left, and a refused token or a limit holds for every source of the account (11). 21 Dec 2026, with T9.7, he decided, as recommended: a source's branch is `main` unless the person names another, and the native confirmation always shows it (1). The same day, with T9.8, he decided, each as recommended: a document keeps the maps of its last confirmed import, and an import with other maps replaces them; the saved maps' preview is made for any newer version of a CSV, synced or added by hand; a plan fans the Cartographer out over the documents of a sync the person names when it starts, listed in the native confirmation (8). Written with them: a decision records the newer versions its confirmation showed, as it records removals, so nothing compares times for a proposal or a decided relation (ADR-035, 10); a proposal resting on a passage of a synced document is tainted (8). Written with it, as the detail of (10) and (12): a connector says whether a source may sync a folder of its account's destination (`ConnectorInfo.syncs_folders`). A routine version that syncs a source names no agent, goal or task, retries nothing and reads no inbox. Its firing begins the sync in the same transaction. It is an overlap while any sync of the source runs, and refused while the source waits. Once the source or its account is removed, the firing is refused and holds the routine. After T9.7's independent review: "the first sync" of (11) is any sync before one has seen the folder, by completing or by keeping a file of it, so that a first sync cut off never leaves its documents looking current (5); and removing an account ends its sources' running syncs in the same transaction, as removing a source does (12, 13).

## ADR-037 — Reading files a stranger may have made

**Status.** Accepted (Silviu, 23 Dec 2026, M10 T10.3; from his decisions of the same day, M10 T10.0 and T10.3), before any code of the reader. Corrected (Silviu, 23 Dec 2026, M10 T10.5, after its independent review): item 3 names the container's key in the registry, what a job does not count and that the reader can read `Program Files`. No limit changed. Extended (Silviu, 24 Dec 2026, M10 T10.5, after the review's second reading): one more layer in item 3, a token that may write nowhere; the container has two keys, not one; two limits on what Windows keeps for the reader. Corrected (Silviu, 24 Dec 2026, after the review's third reading): item 3 names two more things that stay open. No layer changed. Extended (Silviu, 24 Dec 2026, M10 T10.6, after the independent review of the Word and Excel readers): what else is left out, marked, counted and refused (6, 7, 8). Corrected (Silviu, 1 Jan 2027, M10 T10.7): a page that ends early is no longer a limit, the file is refused (8), as the reader has done since T10.6; a run bundle names the original by its SHA-256 and does not hold it (9).
**Problem.** Delego reads four text formats. The documents people have are PDF, Word and Excel files. Such a file is a program's input: reading it means running a parser on bytes a stranger may have chosen. Parsers of these formats have had faults for as long as they have existed, and Core, where Delego would run one most easily, holds the database, the keys and the person's rights. A second danger is quieter. A parser that cannot read a part often says nothing, so a report rests on half a document that looks whole. And such a file can hold text the person never sees, written for a model.
**Decision.**
1. **The formats:** PDF, `.docx` and `.xlsx`. The name chooses the reader and the content must agree with it. Everything else is refused with a reason (8). The four text formats keep their way, with no reader.
2. **The reader is a program of its own,** `delego-reader.exe`, installed beside the engine and of the same version.
   - It holds the parsers and nothing else of Delego: no database, no network code, no keys. The engine and the desktop hold no parser of these formats. A test of their dependency trees checks it.
   - One process reads one file and ends. Nothing it writes reaches the next reading (3 names what can still be seen).
   - Core and the worker only store an original's bytes, hash them and hand them over. They never look inside.
3. **Containment.** The reader runs with all of these, each tried on this Windows on 23 and 24 Dec 2026 (`sources.md`):

   | Layer | What it stops |
   | --- | --- |
   | An AppContainer with no capability, of the less privileged kind | The person's files and Delego's, their registry, Credential Manager, Delego's pipes, another process's memory; Windows' sockets do not even start |
   | A token that may write nowhere, with no privilege but the one to pass through folders | Writing where Windows, or another program, leaves a folder or a key open to every container: leaving something there for the next reading, or filling the disk |
   | The container is new for each reading, with a random name; its folder and its two keys in the registry are removed before the reader starts and its profile deleted after it | Leaving something for the next reading, and two readers reaching each other through a file, a key or an object of theirs. In the trial a container used twice could read what the first reading had left in its folder |
   | A job, joined as the process is made: one process, 512 MiB of memory, 30 s of processor time, an ordinary priority, killed when its last handle closes | Starting a program, taking the computer's memory or processor, outliving Delego |
   | Windows' process mitigations: no window system calls (win32k), no memory both written and run, only Microsoft's libraries, none from another computer, no extension points | A large part of what an attack on the kernel or a second stage needs |
   | Only two inherited handles, its input and its output; an environment of two fixed values; no console; Windows' own folder as its working folder | A secret, a path or a handle that comes along by accident |

   - **All or nothing.** If any layer cannot be made, the reader is not started and the document is refused as "Delego could not close the reader in". There is no setting to read without it.
   - **What a job does not count.** Memory that is shared, Windows' own time for a program and what Windows keeps for the things it holds open are not in a job's limits. Delego measures them itself about every 2 ms, and ends a reader that is above a limit, holds more than 1,000 things open or makes Windows keep more than 2 MiB to describe it. Some of what Windows keeps for a program is counted as nobody's; so a reader is also ended when Windows holds 1 GiB more for the whole computer than before it started.
   - **What stays open.** The reader can read the files every program may read: Windows' own and those of the installed programs (`Program Files`), none of the person's. It can use a processor for 30 s, and for a moment, between two measurements or during one call to Windows, more memory than its limit. It could delete a file in a folder that lets every container delete what is in it; Delego makes no such folder. Two readers, both taken over by hostile files, could pass each other small signals through files both may read: one holds a file open, or reads it and so changes the time it was last read. A document read at the moment a hostile one makes Windows hold that much memory may be refused with it, and can be added again. A fault in Windows' kernel is outside what Delego protects against (`security.md` §1).
   - A container left behind by a computer that stopped is deleted when Core starts.
4. **Who starts it.** Core, for a document the person adds, a sync and "Read again"; the worker, for the inbox. Both go through one function, the only one that can start the reader, in `delego-win`. A test checks that nothing else names the program.
5. **In and out.** The bytes and the format go in on its input. One answer comes back on its output, within 60 s and 16 MiB, and then the process is ended whatever it does.
   - **No path, name or address** goes in: the reader knows the format and the bytes.
   - **The answer is untrusted** as the file is. It is checked before anything is kept: its shape, with no unknown field; its sizes; text that is UTF-8 with no control character but line breaks and tabs; places that follow one another and cover the text exactly; counts within their limits.
   - **A refusal is a code from a closed list,** with a page, a sheet or a cell. Delego writes the sentence. No text of the file or of the reader ever stands in a message as if Delego said it.
   - An answer that does not pass, or none, is a refusal: "the reader failed on this file".
   - **Limit.** A file that takes the reader over can make it answer anything, also that nothing was hidden. It gains no more than its author could have written in a plain text file.
6. **What a reading holds: the text a person sees,** in the file's order, each part with its place.
   - **A PDF.** The visible text of each page, in the order the file draws it, with a line for each line and a gap in a line as a tab. A word cut at the end of a line stays cut, with its hyphen and the new line, as on the page (Silviu, 23 Dec 2026): neither Word nor LibreOffice says in a PDF which hyphens only cut a line, and Delego does not guess. The search also finds the whole word (M10 T10.7). Ligatures become letters. A filled form field and a note written on the page are text. Place: the page, counted from 1.
   - **A Word file.** Paragraphs, table cells, headers, footers, footnotes, endnotes (numbered on from the last footnote) and text boxes; text added by a tracked change, as Word shows it. A field gives the words saved for it, unless Word works them out again as it opens the file; of those only a page's number and a date in digits are read, and marked (7). Place: the paragraph's number with the heading it stands under, since a Word file does not know its pages.
   - **An Excel file.** Each visible sheet as a table, one line a row. Place: the sheet and the row. A cell gives **the value the file keeps** (Silviu): a number in its shortest exact form with a point, a date as `2026-12-23`, with its time when it has one, a formula's last saved result. Delego computes nothing. A merged cell's value stands in the first of its cells that a person sees.
   - Nothing is followed or run: no link, outside reference, embedded file, macro, script or field.
7. **What the file hides is left out, and said** (Silviu).
   - **Left out:** hidden sheets, rows and columns; text marked hidden or drawn invisible, outside the page or in a layer that is off; comments; text a tracked change deleted; document properties; attachments and embedded files. Also text a person does not see as the file opens: under a folded heading, or with no room for it in its row, box, frame, column or page, and what a frozen pane keeps out of reach. A text with less than about half in sight counts as not seen; how much that is, Delego estimates.
   - **Said with the document,** by kind and count: "2 hidden sheets and 3 comments not read". Also what a person sees and Delego does not read: pictures, the numbers Word gives by itself (of lists, and of pages and dates where the file keeps none in digits), and the words an Excel format adds to a value ("NOT " before it).
   - **Read, and marked:** text that is only hard to see, white or tiny; text of which more than about a word is out of sight; and what the program works out again as it opens the file, so that a person may see something else: words an Excel formula gave, and a page's number or a date a Word field gave. White text is often a title on a dark ground, and Delego does not judge what is behind it.
   - A page that is only a picture does not refuse the file. It is named: "page 5 is a picture, not read".
8. **A reading is whole or there is none** (Silviu). A file is refused, with its reason and place, when it:
   - is not what its name says, or is damaged or cut short;
   - needs a password;
   - holds macros;
   - is scanned: no page of the PDF has visible text;
   - has text that cannot be read: a font that cannot be loaded or does not say its letters;
   - has a formula with no saved result, or one the file says is still to be computed;
   - shows something that only the program itself could work out: an Excel rule that may hide a value and has to be computed, a form only a later Office knows, a text box whose text goes on in another, letters turned against their own direction, words seen in another order than the file has them, a font that draws signs under letters' names;
   - is an Excel file with two sheets whose names a person cannot tell apart, since a citation would name both;
   - is above a limit (11).

   The PDF library says nothing when it repairs a file or drops a part. So the reader checks a PDF's end and its table of objects itself, refuses when the library reports a font it could not load, and counts letters without text. A fault inside a page's own instructions could end that page early with nothing to show it, so Delego's own code also goes through each page's instructions and lists the texts the page must show; where the library draws anything else, the file is refused.
9. **What is kept.** The original, by its SHA-256 as every content; the reading, as content of its own; and with them the reader's version and what was left out. A document's version is its original together with its reading: passages, search and citations rest on the reading, and the place leads back to the original. Backup, restore and retention hold both. A run bundle holds neither (Silviu, 1 Jan 2027): it holds the passages the run was given, each with its place, and the original's SHA-256, so whoever has the file can check that it is the one the run read.
   - **A newer reader changes nothing already read** (Silviu). A citation shows the words it rested on. "Read again" makes a new version of the document when the reading differs, and what rests on the old one needs a look (ADR-035, 10).
   - The same bytes with the same reader's version are not read twice.
10. **Always untrusted** (Silviu, T10.0). A document read this way taints as the inbox's and a source's do, also when the person added it. What is imported or proposed from it is tainted.
11. **Limits.**
    - 16 MiB a file, by every way in. The text formats keep 1 MiB in the inbox and in a source.
    - A source may keep 256 MiB in all, in place of the 64 MiB of ADR-036 (4), since these files are larger.
    - Of an Office file: 2,000 parts, 256 MiB unpacked in all, counted while it is unpacked and never believed from what the archive says; 256 levels of nesting; a document type declaration is refused.
    - 2,000 pages, 200 sheets, 200,000 rows, 8 MiB of text. An import keeps its own limits (ADR-035).
    - Core reads one file at a time. Each run reads one at a time.
12. **The parsers.**
    - **PDF:** `hayro-interpret` 0.10, pinned exactly, with its standard fonts (BSD licence). It gives each letter with its place, its colour and whether it is drawn. It forbids `unsafe` in its own code; some of the 52 crates it brings do not, and it decodes pictures Delego has no use for. The containment is what makes that acceptable. Without the standard fonts it silently dropped all text in a font the file does not hold.
    - **Word and Excel:** a small reader of our own over `quick-xml` and `miniz_oxide`, which Delego's tree already has and which forbid `unsafe`. It unpacks an archive's known parts in memory and never writes one. It takes only what (6) names and refuses an unknown compression.
    - **Not chosen.** `pdf-extract` (an unmaintained dependency, RUSTSEC-2026-0192). `lopdf` (its text comes without its place on the page). PDFium (a C++ program built by others). `calamine` (three advisories for memory and crashes on hostile files, and it does not say which rows and columns are hidden). `zip` (eight advisories in October 2026, most in features Delego would not use). Word itself, or Windows' own readers (they need the person's rights, and Word may not be there).
    - The readers are fuzzed, as the stream parsers are.
13. **Unchanged.** The policy, approvals, grants, data classes and localities. The tiers of ADR-035 and the only ways into each. A sheet's import has a CSV's preview, native confirmation and refusals. No tool, connector or destination is added.
14. **Local tool servers (ADR-028).** This containment shows the AppContainer works for a program of ours that needs nothing. A tool server needs files, network and libraries of its own, so ADR-028 stays open.
15. **Outside this ADR.** Reading pictures (OCR), `.pptx`, `.doc`, `.xls`, `.xlsm`, showing the original inside Delego, and writing any of these formats.

**Consequences.**
- **`delego-win`:** starting a contained process, with `unsafe` for the attribute list, the container and the job. Independent review, as for the reader (T10.5, T10.6).
- **A new program** in the installer, the update package and the clean-machine run, about 5 MB.
- **Ledger:** a migration for the reading, its reader's version, each passage's place and what was left out (T10.7).
- **`dependencies.md`:** `hayro-interpret` and what it brings, at T10.6.
- **ADR-036** (4) and (5): a source also keeps `.pdf`, `.docx` and `.xlsx` files, with the limits of (11); a file the reader refuses is skipped with its reason, as one that is not UTF-8 is.
- **Gates** Q29 (document reading) and Q30 (reader containment); the workload is W7.
- **Cost, measured:** about 10 ms to start the reader, 11 ms for a container of its own, 10 ms to read a page or two.

**History.** 23 Dec 2026, at T10.0, Silviu decided, each as recommended: the three formats, a separate process with no network and no files, a sheet imported as a table, and such a file always untrusted. The same day, at T10.3, each as recommended: hidden text is left out and said (7); a file read only in part is refused (8); a cell gives the value the file keeps (6); a document already read stays as it was until the person reads it again (9). He accepted the ADR the same day, with what it settles beyond those: pictures and Word's own list numbers are not read but named (7), a page that is only a picture does not refuse a PDF (7), and the limits of 16 MiB a file and 256 MiB a source (11). The same day, at T10.4, W7's first files showed that (6) as accepted would have joined almost every cut word with a hyphen the word does not have ("re-sponsibilities"); he decided, as recommended, that a cut word stays as the page shows it. 24 Dec 2026, at T10.6, after the reader of Word and Excel files was reviewed twice, he decided what (6), (7) and (8) say beyond that: the two new marks, the new count and the new reasons to refuse. 25 Dec 2026, after its third reading: a page's number and a date that a Word field gave are read and marked as an Excel formula's words are. 1 Jan 2027, at the start of T10.7, each as recommended: a task's proof stays without the files it read, as since M7, and names each by its SHA-256 (9); the limit of (8) that T10.6 closed is taken out of the text.
