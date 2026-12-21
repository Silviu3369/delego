-- Routines that sync a source (M9 T9.7; ADR-036, 10).
--
-- A routine version either names an agent, whose task each firing creates (M5 T5.9), or names a
-- source, which each firing syncs instead of creating a task. A version that syncs has no agent,
-- goal or task, no retries (Delego tries no sync again by itself) and reads no inbox; its tools
-- are none. Its firings keep the routine clock, the overlap rule (a firing while a sync of the
-- source runs is OVERLAP) and gate Q14's guarantees: one sync per (routine, version, instant),
-- recorded with the firing in one transaction.
--
-- SQLite cannot change NOT NULL or a CHECK constraint in place, so both tables are rebuilt as
-- migrations 0012 and 0028 rebuild theirs: a new table, every row copied, the old one dropped, the
-- new one renamed, its indexes made again. Foreign keys are off while migrations run, and
-- `PRAGMA foreign_key_check` runs before the commit. No view or trigger uses either table.

CREATE TABLE routines_new (
    id                TEXT NOT NULL,                  -- a RoutineId, across its versions
    version           INTEGER NOT NULL CHECK (version >= 1),
    workspace_id      TEXT NOT NULL REFERENCES workspaces (id),
    name              TEXT NOT NULL CHECK (length(name) >= 1),
    agent_id          TEXT,                           -- NULL for a version that syncs a source
    agent_version     INTEGER CHECK (agent_version IS NULL OR agent_version >= 1),
    goal              TEXT CHECK (goal IS NULL OR length(goal) >= 1),
    task_json         TEXT,                           -- {"config", "acceptance"}: each firing's task
    trigger_json      TEXT NOT NULL,                  -- {"every": "day"|"week", "on"?, "at": "HH:MM"}
    time_zone         TEXT NOT NULL,                  -- an IANA name
    overlap           TEXT NOT NULL CHECK (overlap IN ('SKIP')),
    missed            TEXT NOT NULL CHECK (missed IN ('SKIP', 'LATEST_ONCE')),
    retries           INTEGER NOT NULL CHECK (retries BETWEEN 0 AND 3),
    inbox             TEXT CHECK (inbox IN ('NEW')),
    status            TEXT NOT NULL CHECK (status IN
                          ('DRAFT', 'ENABLED', 'PAUSED', 'NEEDS_REVIEW', 'SUPERSEDED')),
    status_reason     TEXT,
    enabled_by        TEXT,
    enabled_at        INTEGER,
    considered_until  INTEGER,                        -- UTC milliseconds
    inbox_seen_json   TEXT,                           -- {name: sha256}, for inbox = 'NEW'
    created_at        INTEGER NOT NULL,
    tools_json        TEXT,
    sync_source_id    TEXT REFERENCES sync_sources (id), -- the source each firing syncs
    PRIMARY KEY (id, version),
    CHECK (status = 'DRAFT' OR enabled_at IS NOT NULL OR status = 'SUPERSEDED'),
    CHECK (status <> 'ENABLED' OR (enabled_by IS NOT NULL AND considered_until IS NOT NULL)),
    -- A version names an agent or a source, never both and never neither.
    CHECK ((agent_id IS NULL) = (sync_source_id IS NOT NULL)),
    CHECK (agent_id IS NULL OR (agent_version IS NOT NULL AND goal IS NOT NULL
                                AND task_json IS NOT NULL)),
    CHECK (sync_source_id IS NULL OR (agent_version IS NULL AND goal IS NULL AND task_json IS NULL
                                      AND retries = 0 AND inbox IS NULL AND tools_json IS '[]'))
) STRICT;

INSERT INTO routines_new
    (id, version, workspace_id, name, agent_id, agent_version, goal, task_json, trigger_json,
     time_zone, overlap, missed, retries, inbox, status, status_reason, enabled_by, enabled_at,
     considered_until, inbox_seen_json, created_at, tools_json)
SELECT id, version, workspace_id, name, agent_id, agent_version, goal, task_json, trigger_json,
       time_zone, overlap, missed, retries, inbox, status, status_reason, enabled_by, enabled_at,
       considered_until, inbox_seen_json, created_at, tools_json
FROM routines;

DROP TABLE routines;
ALTER TABLE routines_new RENAME TO routines;

CREATE UNIQUE INDEX routines_one_enabled ON routines (id) WHERE status = 'ENABLED';
CREATE INDEX routines_by_workspace ON routines (workspace_id, status);

-- A firing that runs (ON_TIME or LATE) made exactly one task or one sync; any other made none.
-- A sync firing has no attempts and is never tried again.
CREATE TABLE routine_firings_new (
    routine_id    TEXT NOT NULL,
    version       INTEGER NOT NULL,
    scheduled_at  INTEGER NOT NULL,                   -- the instant, UTC milliseconds
    local_time    TEXT NOT NULL,                      -- the instant in the routine's zone, RFC 9557
    outcome       TEXT NOT NULL CHECK (outcome IN
                      ('ON_TIME', 'LATE', 'MISSED', 'OVERLAP', 'REFUSED', 'NOTHING_NEW')),
    reason        TEXT,
    inputs_json   TEXT NOT NULL,                      -- [{"name", "sha256"}]: inbox files named
    task_id       TEXT UNIQUE REFERENCES tasks (id),
    attempts      INTEGER NOT NULL CHECK (attempts BETWEEN 0 AND 4),
    retry_at      INTEGER,
    decided_at    INTEGER NOT NULL,
    sync_id       TEXT UNIQUE REFERENCES syncs (id),
    PRIMARY KEY (routine_id, version, scheduled_at),
    FOREIGN KEY (routine_id, version) REFERENCES routines (id, version),
    CHECK ((outcome IN ('ON_TIME', 'LATE')) = (task_id IS NOT NULL OR sync_id IS NOT NULL)),
    CHECK (task_id IS NULL OR sync_id IS NULL),
    CHECK ((task_id IS NULL) = (attempts = 0)),
    CHECK (retry_at IS NULL OR task_id IS NOT NULL)
) STRICT;

INSERT INTO routine_firings_new
    (routine_id, version, scheduled_at, local_time, outcome, reason, inputs_json, task_id,
     attempts, retry_at, decided_at)
SELECT routine_id, version, scheduled_at, local_time, outcome, reason, inputs_json, task_id,
       attempts, retry_at, decided_at
FROM routine_firings;

DROP TABLE routine_firings;
ALTER TABLE routine_firings_new RENAME TO routine_firings;
