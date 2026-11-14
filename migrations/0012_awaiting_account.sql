-- M5 T5.1, ADR-033: an operation may wait for its account (AWAITING_ACCOUNT).
--
-- SQLite cannot change a CHECK constraint in place, so `operations` is rebuilt the way SQLite
-- documents for such changes (lang_altertable.html, "Making Other Kinds Of Table Schema
-- Changes"): a new table, every row copied, the old one dropped, the new one renamed, its index
-- created again. The migration runner turns foreign keys off around the migration's transaction
-- and runs `PRAGMA foreign_key_check` before it commits, so `attempts` and `approvals`, which
-- reference `operations`, are checked against the rebuilt table. Nothing else references it,
-- and no view or trigger uses it.

CREATE TABLE operations_new (
    id               TEXT PRIMARY KEY,
    run_id           TEXT NOT NULL REFERENCES runs (id),
    step_key         TEXT NOT NULL,
    kind             TEXT NOT NULL CHECK (kind IN ('MODEL', 'TOOL')),
    digest           BLOB CHECK (digest IS NULL OR length(digest) = 32),
    status           TEXT NOT NULL CHECK (status IN
                         ('PROPOSED', 'DENIED', 'AWAITING_APPROVAL', 'DISPATCHING',
                          'SUCCEEDED', 'FAILED', 'UNKNOWN', 'CANCELLED', 'AWAITING_ACCOUNT')),
    idempotency_key  TEXT NOT NULL,
    receipt_ref      TEXT,
    created_at       INTEGER NOT NULL,
    -- One operation per step of a run: replaying a step finds the same operation (T1.4).
    UNIQUE (run_id, step_key),
    -- A tool action is always bound to its action digest (ADR-012).
    CHECK (kind = 'MODEL' OR digest IS NOT NULL)
) STRICT;

INSERT INTO operations_new
    (id, run_id, step_key, kind, digest, status, idempotency_key, receipt_ref, created_at)
SELECT id, run_id, step_key, kind, digest, status, idempotency_key, receipt_ref, created_at
FROM operations;

DROP TABLE operations;

ALTER TABLE operations_new RENAME TO operations;

CREATE INDEX operations_by_run ON operations (run_id);
