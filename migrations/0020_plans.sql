-- Plans (M6 T6.1; ADR-034).
--
-- A plan is versioned like a routine: a change is a new version, and a version's definition
-- never changes. A version holds its steps (`steps_json`): each with a key, an agent at the
-- version the person saw, the task its run gets (goal, the person's choices, acceptance), the
-- steps it waits for, the outputs it takes from earlier steps ({"step", "path"}) and the outputs
-- it owns (artifact paths). It also holds the plan's limits across its steps (`limits_json`:
-- model calls, total tokens, rework rounds, a deadline). The ledger refuses, when a version is
-- written, steps that cannot work together: a cycle, an input from a step it does not wait for
-- or that does not own it, two steps that may run at once owning one output.
--
-- A plan run is one approved run of the latest version: RUNNING, WAITING (a step failed or a
-- limit was spent: the person decides), STOPPED or SUCCEEDED. Each of its steps is PENDING until
-- Core starts it, which creates its task with its first run in the same transaction (`task_id`,
-- once), then RUNNING, SUCCEEDED (with the exact versions of what it owns, `outputs_json`),
-- FAILED or STOPPED. `acts_outside` says the step's run may act outside Delego: such a step runs
-- alone. Written by Core only; every change of a plan run is an event on its own stream.
--
-- Changed on 27 Nov 2026 (M6 T6.4), before any data folder outside the tests had it: a step a
-- coordinator sent back is REWORK until its next run starts; a coordinator whose run ended
-- after sending work back is AGAIN, and runs again once that work succeeded; `next_step` is the
-- ready step the coordinator chose to start next.

CREATE TABLE plans (
    id            TEXT NOT NULL,                  -- a PlanId, across its versions
    version       INTEGER NOT NULL CHECK (version >= 1),
    workspace_id  TEXT NOT NULL REFERENCES workspaces (id),
    name          TEXT NOT NULL CHECK (length(name) >= 1),
    steps_json    TEXT NOT NULL,                  -- [{"key", "agent_id", "agent_version", ...}]
    limits_json   TEXT NOT NULL,                  -- {"model_calls", "total_tokens", ...}
    created_at    INTEGER NOT NULL,
    PRIMARY KEY (id, version)
) STRICT;

CREATE INDEX plans_by_workspace ON plans (workspace_id, id);

CREATE TABLE plan_runs (
    id             TEXT PRIMARY KEY,              -- a PlanRunId: its event stream
    workspace_id   TEXT NOT NULL REFERENCES workspaces (id),
    plan_id        TEXT NOT NULL,
    version        INTEGER NOT NULL,
    status         TEXT NOT NULL CHECK (status IN ('RUNNING', 'WAITING', 'STOPPED', 'SUCCEEDED')),
    status_reason  TEXT,
    approved_by    TEXT NOT NULL,
    started_at     INTEGER NOT NULL,
    deadline_at    INTEGER NOT NULL,
    ended_at       INTEGER,
    next_step      TEXT,
    FOREIGN KEY (plan_id, version) REFERENCES plans (id, version),
    CHECK ((status IN ('STOPPED', 'SUCCEEDED')) = (ended_at IS NOT NULL))
) STRICT;

CREATE INDEX plan_runs_by_workspace ON plan_runs (workspace_id, status);

CREATE TABLE plan_run_steps (
    plan_run_id   TEXT NOT NULL REFERENCES plan_runs (id),
    step_key      TEXT NOT NULL,
    position      INTEGER NOT NULL CHECK (position >= 0),  -- the step's place in the version
    status        TEXT NOT NULL CHECK (status IN
                      ('PENDING', 'RUNNING', 'SUCCEEDED', 'FAILED', 'STOPPED', 'REWORK', 'AGAIN')),
    reason        TEXT,
    task_id       TEXT UNIQUE REFERENCES tasks (id),
    acts_outside  INTEGER NOT NULL DEFAULT 0 CHECK (acts_outside IN (0, 1)),
    outputs_json  TEXT NOT NULL DEFAULT '[]',     -- [{"path", "artifact_id", "version", ...}]
    started_at    INTEGER,
    ended_at      INTEGER,
    PRIMARY KEY (plan_run_id, step_key),
    UNIQUE (plan_run_id, position),
    CHECK ((status = 'PENDING') = (task_id IS NULL)),
    CHECK ((task_id IS NULL) = (started_at IS NULL))
) STRICT;
