-- The coordinator's moves and the issues it found (M6 T6.4; ADR-034 §8).
--
-- A coordinator is a step of the plan that names the steps it `coordinates` (written by the
-- person, approved with the plan). Its run directs only through moves from a closed list, each a
-- built-in tool call the ledger checks against the plan before applying it, in one transaction:
--   REWORK  send a step it coordinates back, with 1 to 10 issues, within the plan's rework rounds;
--   MARK    mark one of the issues it found resolved or open;
--   STOP    recommend stopping: the plan run stops at once;
--   NEXT    choose which ready step starts next.
-- The ledger finds the moving step from the run's task, never from the arguments: only the latest
-- run of a running coordinator step moves. `idempotency_key` is the move's operation's: the same
-- call re-sent after a lost answer is the same move. Every move is an event on the plan run's
-- stream.
--
-- An issue is text a model wrote: it reaches the reworked step only as data, under a sentence
-- Delego writes, and the work board names it by id and status only. It carries the data class of
-- the coordinator's run that wrote it, and a step whose class is lower is shown only that it
-- exists (independent review, 27 Nov 2026; changed before any data folder outside the tests had
-- this migration).

CREATE TABLE plan_moves (
    plan_run_id      TEXT NOT NULL REFERENCES plan_runs (id),
    seq              INTEGER NOT NULL CHECK (seq >= 1),
    by_step          TEXT NOT NULL,
    run_id           TEXT NOT NULL REFERENCES runs (id),
    kind             TEXT NOT NULL CHECK (kind IN ('REWORK', 'MARK', 'STOP', 'NEXT')),
    target           TEXT,                          -- the step or issue it concerns
    detail_json      TEXT NOT NULL,
    idempotency_key  TEXT NOT NULL UNIQUE,
    created_at       INTEGER NOT NULL,
    PRIMARY KEY (plan_run_id, seq)
) STRICT;

CREATE TABLE plan_issues (
    plan_run_id  TEXT NOT NULL REFERENCES plan_runs (id),
    id           TEXT NOT NULL,                     -- `<step>-<round>-<n>`
    step_key     TEXT NOT NULL,
    round        INTEGER NOT NULL CHECK (round >= 1),
    text         TEXT NOT NULL CHECK (length(text) >= 1),
    resolved     INTEGER NOT NULL DEFAULT 0 CHECK (resolved IN (0, 1)),
    data_class   TEXT NOT NULL,                     -- the coordinator's run's
    created_at   INTEGER NOT NULL,
    PRIMARY KEY (plan_run_id, id)
) STRICT;
