-- Routines (M5 T5.9; ADR-019; architecture.md §14).
--
-- A routine is versioned like an agent: a change is a new version, and a version's definition
-- never changes. A version names its agent at the version the person saw (`agent_version`), the
-- task each firing creates (goal, the person's choices, acceptance), its trigger (a local time,
-- every day or on one weekday) and IANA time zone, and its policies: no overlap, what a missed
-- firing does, how many times a failed task is tried again. Only the status changes: DRAFT, then
-- ENABLED by the person (Core checks the agent first: read-only only in M5), PAUSED, NEEDS_REVIEW
-- (its agent changed after it was enabled), SUPERSEDED (a newer version was enabled). At most one
-- version of a routine is ENABLED. `considered_until` is the scheduler's mark: every instant up
-- to it was decided. A version may read the inbox's new files (`inbox` = 'NEW', M5 T5.10):
-- `inbox_seen_json` is then {file name: SHA-256} of what is no longer new, taken when the version
-- is enabled and extended by every firing that named files.
--
-- A firing is one decision about one scheduled instant of one version, unique by
-- (routine, version, instant): ON_TIME or LATE create the task (with its first run, in the same
-- transaction), MISSED, OVERLAP, REFUSED and NOTHING_NEW (no new inbox file to read) create
-- none. `inputs_json` lists the inbox files a firing named, [{"name", "sha256"}]. `attempts` counts the runs created for
-- the task, `retry_at` is when the next one is due. Written by Core only; every change is an
-- event on the workspace stream.

CREATE TABLE routines (
    id                TEXT NOT NULL,                  -- a RoutineId, across its versions
    version           INTEGER NOT NULL CHECK (version >= 1),
    workspace_id      TEXT NOT NULL REFERENCES workspaces (id),
    name              TEXT NOT NULL CHECK (length(name) >= 1),
    agent_id          TEXT NOT NULL,
    agent_version     INTEGER NOT NULL CHECK (agent_version >= 1),
    goal              TEXT NOT NULL CHECK (length(goal) >= 1),
    task_json         TEXT NOT NULL,                  -- {"config", "acceptance"}: each firing's task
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
    PRIMARY KEY (id, version),
    CHECK (status = 'DRAFT' OR enabled_at IS NOT NULL OR status = 'SUPERSEDED'),
    CHECK (status <> 'ENABLED' OR (enabled_by IS NOT NULL AND considered_until IS NOT NULL))
) STRICT;

CREATE UNIQUE INDEX routines_one_enabled ON routines (id) WHERE status = 'ENABLED';
CREATE INDEX routines_by_workspace ON routines (workspace_id, status);

CREATE TABLE routine_firings (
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
    PRIMARY KEY (routine_id, version, scheduled_at),
    FOREIGN KEY (routine_id, version) REFERENCES routines (id, version),
    CHECK ((outcome IN ('ON_TIME', 'LATE')) = (task_id IS NOT NULL)),
    CHECK ((task_id IS NULL) = (attempts = 0)),
    CHECK (retry_at IS NULL OR task_id IS NOT NULL)
) STRICT;
