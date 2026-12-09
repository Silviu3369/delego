-- Retention (M7 T7.9; architecture.md §18; Silviu, 7 Dec 2026 at T7.0 and 9 Dec 2026).
--
-- A run's content is deleted a number of days after the run ends: 90 unless the person chose 30,
-- 365 or never in Settings. Its content is what each model call answered (with its sealed
-- provider state), what each tool returned, the agent's questions and the person's answers. The
-- receipt of an action Delego made outside the computer (class R3) is kept: it says what Delego
-- did there. A plan run's notes are deleted as long after the plan run ends. Kept: the run, its
-- events, its summary, the artifacts it produced and memory the person kept.
--
-- A deleted payload leaves a tombstone with its hash, so the event that carried it still
-- verifies, and anyone can see what was there, how large it was and when it went. A model's usage
-- counts are not content: its tombstone keeps them, part of the run's record of what it used.

CREATE TABLE payload_tombstones (
    -- The payload's id: the event that carried it (events.payload_ref).
    id          TEXT PRIMARY KEY REFERENCES events (id),
    sha256      BLOB NOT NULL CHECK (length(sha256) = 32),
    media_type  TEXT NOT NULL,
    bytes       INTEGER NOT NULL CHECK (bytes >= 0),
    -- What of it is kept: `{"usage": …}` of a model's answer; NULL otherwise.
    kept_json   TEXT,
    rule_days   INTEGER NOT NULL CHECK (rule_days >= 1),
    deleted_at  INTEGER NOT NULL
) STRICT;

-- A plan run's note whose text was deleted. The note's row goes; this keeps its place, its
-- step, its run, its kind and class, and the hash of its text.
CREATE TABLE note_tombstones (
    plan_run_id  TEXT NOT NULL REFERENCES plan_runs (id),
    seq          INTEGER NOT NULL CHECK (seq >= 1),
    step_key     TEXT NOT NULL,
    run_id       TEXT NOT NULL REFERENCES runs (id),
    kind         TEXT NOT NULL,
    data_class   TEXT NOT NULL,
    sha256       BLOB NOT NULL CHECK (length(sha256) = 32),
    created_at   INTEGER NOT NULL,
    rule_days    INTEGER NOT NULL CHECK (rule_days >= 1),
    deleted_at   INTEGER NOT NULL,
    PRIMARY KEY (plan_run_id, seq)
) STRICT;

-- The runs and plan runs whose content was deleted, each once: a sweep never takes them again,
-- and their pages say when and under which rule.
CREATE TABLE content_deleted (
    stream_id   TEXT PRIMARY KEY,           -- a run id or a plan run id
    rule_days   INTEGER NOT NULL CHECK (rule_days >= 1),
    payloads    INTEGER NOT NULL CHECK (payloads >= 0),
    notes       INTEGER NOT NULL CHECK (notes >= 0),
    deleted_at  INTEGER NOT NULL
) STRICT;

-- The workspace's rule: how many days after a run ends its content is kept; NULL: never deleted.
-- No row: 90 days. The person changes it in Settings; it widens nothing.
CREATE TABLE retention_settings (
    workspace_id      TEXT PRIMARY KEY REFERENCES workspaces (id),
    run_content_days  INTEGER CHECK (run_content_days IN (30, 90, 365)),
    changed_at        INTEGER NOT NULL
) STRICT;
