-- Fan-out (M6 T6.6; ADR-034 §4; Silviu, 5 Dec 2026): a fan-out step runs the same brief over each
-- item of a list, each item its own task and runs. The step's own row has no task: its items do.
--
-- SQLite cannot change a CHECK constraint in place, so `plan_run_steps` is rebuilt the way
-- migration 0012 rebuilds `operations`: a new table, every row copied, the old one dropped, the
-- new one renamed. Foreign keys are off while migrations run, and `PRAGMA foreign_key_check`
-- runs before the commit. No index, view or trigger used the old table.

CREATE TABLE plan_run_steps_new (
    plan_run_id   TEXT NOT NULL REFERENCES plan_runs (id),
    step_key      TEXT NOT NULL,
    position      INTEGER NOT NULL CHECK (position >= 0),
    status        TEXT NOT NULL CHECK (status IN
                      ('PENDING', 'RUNNING', 'SUCCEEDED', 'FAILED', 'STOPPED', 'REWORK', 'AGAIN')),
    reason        TEXT,
    task_id       TEXT UNIQUE REFERENCES tasks (id),
    acts_outside  INTEGER NOT NULL DEFAULT 0 CHECK (acts_outside IN (0, 1)),
    outputs_json  TEXT NOT NULL DEFAULT '[]',
    started_at    INTEGER,
    ended_at      INTEGER,
    -- 1 for a fan-out step: no task of its own, never acting outside Delego (its tools stay up
    -- to R2); started once its first item started.
    fan_out       INTEGER NOT NULL DEFAULT 0 CHECK (fan_out IN (0, 1)),
    PRIMARY KEY (plan_run_id, step_key),
    UNIQUE (plan_run_id, position),
    CHECK (fan_out = 1 OR (status = 'PENDING') = (task_id IS NULL)),
    CHECK (fan_out = 1 OR (task_id IS NULL) = (started_at IS NULL)),
    CHECK (fan_out = 0 OR (task_id IS NULL AND acts_outside = 0)),
    CHECK (fan_out = 0 OR (status = 'PENDING') = (started_at IS NULL))
) STRICT;

INSERT INTO plan_run_steps_new
    (plan_run_id, step_key, position, status, reason, task_id, acts_outside, outputs_json,
     started_at, ended_at)
SELECT plan_run_id, step_key, position, status, reason, task_id, acts_outside, outputs_json,
       started_at, ended_at
FROM plan_run_steps;

DROP TABLE plan_run_steps;

ALTER TABLE plan_run_steps_new RENAME TO plan_run_steps;

-- The items of a plan run's fan-out steps, in order: item n is the n-th of its step's list, or
-- one its coordinator added (`added_by`: `plan`, or that step's key). Its text reaches its run
-- only as data. Each item's task is created once, with its first run, as a step's is.
CREATE TABLE plan_run_items (
    plan_run_id   TEXT NOT NULL,
    step_key      TEXT NOT NULL,
    item          INTEGER NOT NULL CHECK (item >= 1),
    text          TEXT NOT NULL,
    added_by      TEXT NOT NULL,
    status        TEXT NOT NULL CHECK (status IN
                      ('PENDING', 'RUNNING', 'SUCCEEDED', 'FAILED', 'STOPPED', 'REWORK')),
    reason        TEXT,
    task_id       TEXT UNIQUE REFERENCES tasks (id),
    outputs_json  TEXT NOT NULL DEFAULT '[]',
    started_at    INTEGER,
    ended_at      INTEGER,
    PRIMARY KEY (plan_run_id, step_key, item),
    FOREIGN KEY (plan_run_id, step_key) REFERENCES plan_run_steps (plan_run_id, step_key),
    CHECK ((status = 'PENDING') = (task_id IS NULL)),
    CHECK ((task_id IS NULL) = (started_at IS NULL))
) STRICT;

-- Every task of a plan run, a step's or an item's, with its step and its status: how a run is
-- found to be a plan step's (its notes, its outputs, a stop's cancellations).
CREATE VIEW plan_run_tasks AS
    SELECT plan_run_id, step_key, NULL AS item, task_id, status
    FROM plan_run_steps WHERE task_id IS NOT NULL
    UNION ALL
    SELECT plan_run_id, step_key, item, task_id, status
    FROM plan_run_items WHERE task_id IS NOT NULL;
