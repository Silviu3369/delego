# Independent review of security-critical code

The procedure for reviewing changes to Delego's security-critical crates. Silviu decided it on 27 Nov 2026, in place of reviewing them himself, which would take him months. Any AI coding tool can follow it (ADR-027).

## Why

The security-critical crates decide what an agent may do and keep the record of what it did:
- `delego-policy`: who may act, and whether an approval or a grant covers an action;
- the `delego-tools` dispatcher: every external effect passes through it;
- `delego-ledger`: the durable record, the state machines and the event chain;
- `delego-win`: all `unsafe` code, the native confirmation, credentials and the named pipe;
- `delego-package`: which update packages a build accepts, and so what code is installed (ADR-030, M7 T7.7);
- the reader of PDF, Word and Excel files (ADR-037, M10): `apps/reader`, and the check of what it answers in `delego_domain::reading`.

An error there widens authority or loses the record. The tool that wrote a change has the same blind spots when it checks its own work. So each change is reviewed by a reviewer that did not write it.

## Who reviews

The reviewer is **an independent reviewer**: an agent of an AI coding tool that did not write the change, started without the author's conversation or notes. It gets only:
- the commits to review;
- this procedure;
- the repository.

It reads; it changes nothing.

This is weaker than an independent human expert. Before any public release, a professional security review comes on top (ADR-025).

## What the reviewer does

1. **Read the rules.** These are `AGENTS.md` ("Rules that must never be broken"), `docs/security.md`, and the ADRs the change names.
2. **Read the change.** It is the diff of the given range for the security-critical crates, and the tests that come with it. It also reads the callers of every changed function, so that it judges how the change is used and not only how it looks.
3. **Check each invariant the change claims or touches.** The questions are:
   - **Authority.** Can any path widen what a run may do, through a model's words, a tool's argument, untrusted content or a race between two transactions? Is every decision still made by `delego-policy` and the dispatcher?
   - **Exactly once.** Is each state change and its event one transaction? Can a crash, a retry or a duplicate request apply something twice or lose it? Is an idempotency key honoured?
   - **The state machines.** Is every transition allowed by its table? Can a record reach a state no rule expects?
   - **Isolation.** Does every query keep to its workspace? Is a data class ever shown above the reader's class?
   - **Model text.** Does text a model wrote ever reach a place treated as trusted: a system text, the work board, a reason Core shows, a SQL statement?
   - **Errors.** Does a failure leave a consistent record and refuse, rather than allow?
   - **Simplicity.** Are functions small and types explicit, with no clever generics or macros, and a comment stating each invariant?
4. **Report the findings, most severe first.** For each finding the reviewer gives:
   - the file and line;
   - what is wrong;
   - a concrete scenario that shows it (inputs or state, then the wrong outcome);
   - a severity: **critical** (authority widens, the record is lost or wrong, data leaks), **important** (a real bug of lesser reach), or **minor** (clarity, a missing test).

   It writes "no finding" when it finds none, and never pads the list.

## What happens to the findings

The author verifies each finding against the code.
- **A real one** is fixed, with a test that fails before the fix.
- **One that is not real** is answered with the reason.

The review is recorded in the milestone's task status: the range reviewed, the reviewer, the findings and what became of each. Silviu reads a short summary in Romanian and decides whether anything needs more.
