-- Agent definitions (M5 T5.3; ux.md §4.4, architecture.md §7): reusable behaviour, a model
-- choice and an authority envelope, versioned like skills. Written by Core; every change is an
-- event on the workspace stream.
--
-- A row is one version and never changes, except that retiring an agent marks every version of
-- it: runs keep naming the version they pinned. An agent follows one skill for its whole life.
-- Its tools only narrow that skill's (Core checks it when the version is written); NULL means
-- every tool the skill requests. Its model is a default a task may replace; NULL means none.

CREATE TABLE agents (
    id            TEXT NOT NULL,          -- `delego/<name>` for a first-party agent, else a UUIDv7
    version       INTEGER NOT NULL CHECK (version >= 1),
    workspace_id  TEXT NOT NULL REFERENCES workspaces (id),
    name          TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    role          TEXT NOT NULL,
    purpose       TEXT NOT NULL,
    skill_id      TEXT NOT NULL,
    tools_json    TEXT,                   -- a JSON list of tool ids, or NULL
    model_json    TEXT,                   -- {"provider": ..., "model": ...}, or NULL
    budgets_json  TEXT NOT NULL,          -- the limits a task starts with
    first_party   INTEGER NOT NULL CHECK (first_party IN (0, 1)),
    created_at    INTEGER NOT NULL,
    retired_at    INTEGER,
    PRIMARY KEY (id, version)
) STRICT;
