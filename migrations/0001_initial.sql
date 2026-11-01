-- Migration 0001 (M1 T1.1): the tables M1 needs (architecture.md §9).
--
-- Conventions: ids are UUIDv7 in their canonical text form; timestamps are UTC milliseconds
-- since the Unix epoch (INTEGER); hashes and digests are 32-byte SHA-256 values (BLOB); booleans
-- are 0/1. Every table is STRICT, so SQLite rejects values of the wrong type. Status columns only
-- accept the names defined in delego-domain (a storage test keeps both lists equal).

CREATE TABLE workspaces (
    id              TEXT PRIMARY KEY,
    name            TEXT NOT NULL,
    data_policy_id  TEXT,                    -- the data policy table arrives in M2
    created_at      INTEGER NOT NULL
) STRICT;

CREATE TABLE tasks (
    id               TEXT PRIMARY KEY,
    workspace_id     TEXT NOT NULL REFERENCES workspaces (id),
    owner            TEXT NOT NULL,
    goal             TEXT NOT NULL,
    acceptance_json  TEXT NOT NULL,
    created_at       INTEGER NOT NULL
) STRICT;

CREATE TABLE runs (
    id                  TEXT PRIMARY KEY,
    task_id             TEXT NOT NULL REFERENCES tasks (id),
    status              TEXT NOT NULL CHECK (status IN
                            ('QUEUED', 'ACTIVE', 'WAITING', 'SUCCEEDED', 'FAILED', 'CANCELLED', 'EXPIRED')),
    waiting_reason      TEXT CHECK (waiting_reason IN
                            ('APPROVAL', 'USER_INPUT', 'RETRY_DELAY', 'RECONCILIATION',
                             'MISSING_CAPABILITY', 'PROVIDER_UNAVAILABLE', 'CONNECTION_REQUIRED')),
    phase               TEXT NOT NULL CHECK (phase IN
                            ('PREPARING', 'RETRIEVING', 'PLANNING', 'ACTING', 'VERIFYING', 'FINALISING')),
    pinned_config_json  TEXT NOT NULL,
    taint               INTEGER NOT NULL CHECK (taint IN (0, 1)),
    lease_owner         TEXT,
    lease_expires_at    INTEGER,
    fence               INTEGER NOT NULL DEFAULT 0 CHECK (fence >= 0),
    cancel_requested    INTEGER NOT NULL DEFAULT 0 CHECK (cancel_requested IN (0, 1)),
    deadline_at         INTEGER,
    created_at          INTEGER NOT NULL,
    -- A waiting run always says why; no other run has a waiting reason.
    CHECK ((status = 'WAITING') = (waiting_reason IS NOT NULL)),
    -- A lease has an owner and an expiry, or neither.
    CHECK ((lease_owner IS NULL) = (lease_expires_at IS NULL))
) STRICT;

CREATE TABLE operations (
    id               TEXT PRIMARY KEY,
    run_id           TEXT NOT NULL REFERENCES runs (id),
    step_key         TEXT NOT NULL,
    kind             TEXT NOT NULL CHECK (kind IN ('MODEL', 'TOOL')),
    digest           BLOB CHECK (digest IS NULL OR length(digest) = 32),
    status           TEXT NOT NULL CHECK (status IN
                         ('PROPOSED', 'DENIED', 'AWAITING_APPROVAL', 'DISPATCHING',
                          'SUCCEEDED', 'FAILED', 'UNKNOWN', 'CANCELLED')),
    idempotency_key  TEXT NOT NULL,
    receipt_ref      TEXT,
    created_at       INTEGER NOT NULL,
    -- One operation per step of a run: replaying a step finds the same operation (T1.4).
    UNIQUE (run_id, step_key),
    -- A tool action is always bound to its action digest (ADR-012).
    CHECK (kind = 'MODEL' OR digest IS NOT NULL)
) STRICT;

CREATE TABLE attempts (
    id            TEXT PRIMARY KEY,
    operation_id  TEXT NOT NULL REFERENCES operations (id),
    n             INTEGER NOT NULL CHECK (n >= 1),
    started_at    INTEGER NOT NULL,
    ended_at      INTEGER,
    outcome       TEXT,
    error_class   TEXT,
    UNIQUE (operation_id, n)
) STRICT;

-- The event log is also the outbox: clients read it by gseq (architecture.md §9, §10.4).
-- AUTOINCREMENT: a gseq is never reused, even after old events are deleted by retention.
CREATE TABLE events (
    gseq            INTEGER PRIMARY KEY AUTOINCREMENT,
    id              TEXT NOT NULL UNIQUE,
    stream_id       TEXT NOT NULL,           -- a run id, or a workspace id for events not tied to a run
    seq             INTEGER NOT NULL CHECK (seq >= 1),
    kind            TEXT NOT NULL,
    schema_version  INTEGER NOT NULL CHECK (schema_version >= 1),
    causation_id    TEXT,
    correlation_id  TEXT,
    payload_ref     TEXT,
    payload_hash    BLOB CHECK (payload_hash IS NULL OR length(payload_hash) = 32),
    prev_hash       BLOB NOT NULL CHECK (length(prev_hash) = 32),
    hash            BLOB NOT NULL CHECK (length(hash) = 32),
    created_at      INTEGER NOT NULL,
    UNIQUE (stream_id, seq)
) STRICT;

CREATE TABLE approvals (
    id              TEXT PRIMARY KEY,
    operation_id    TEXT NOT NULL REFERENCES operations (id),
    digest          BLOB NOT NULL CHECK (length(digest) = 32),
    policy_version  TEXT NOT NULL,
    decision        TEXT CHECK (decision IN ('APPROVED', 'DENIED')),
    approver        TEXT,
    created_at      INTEGER NOT NULL,
    expires_at      INTEGER NOT NULL,
    decided_at      INTEGER,
    consumed_at     INTEGER,
    -- A decision has a time; only an approved decision can be consumed, and only once.
    CHECK ((decision IS NULL) = (decided_at IS NULL)),
    CHECK (consumed_at IS NULL OR decision = 'APPROVED')
) STRICT;

CREATE TABLE grants (
    id                 TEXT PRIMARY KEY,
    workspace_id       TEXT NOT NULL REFERENCES workspaces (id),
    tool_id            TEXT NOT NULL,
    operation          TEXT NOT NULL,
    connection_id      TEXT,
    destination        TEXT,
    param_bounds_json  TEXT NOT NULL,
    data_class         TEXT NOT NULL CHECK (data_class IN ('PUBLIC', 'INTERNAL', 'CONFIDENTIAL', 'SECRET')),
    created_at         INTEGER NOT NULL,
    expires_at         INTEGER NOT NULL,
    revoked_at         INTEGER
) STRICT;

-- Minimal for M1; staging, hashing and promotion arrive in M2.
CREATE TABLE artifacts (
    id            TEXT PRIMARY KEY,
    workspace_id  TEXT NOT NULL REFERENCES workspaces (id),
    run_id        TEXT REFERENCES runs (id),
    version       INTEGER NOT NULL CHECK (version >= 1),
    sha256        BLOB NOT NULL CHECK (length(sha256) = 32),
    media_type    TEXT NOT NULL,
    taint         INTEGER NOT NULL CHECK (taint IN (0, 1)),
    path_id       TEXT NOT NULL,
    created_at    INTEGER NOT NULL
) STRICT;

-- Idempotent IPC commands: a repeated request id returns the stored response (architecture.md §10.2).
CREATE TABLE request_log (
    request_id     TEXT PRIMARY KEY,
    kind           TEXT NOT NULL,
    response_json  TEXT NOT NULL,
    created_at     INTEGER NOT NULL
) STRICT;

CREATE INDEX runs_by_status ON runs (status);
CREATE INDEX operations_by_run ON operations (run_id);
CREATE INDEX events_by_stream ON events (stream_id, seq);
CREATE INDEX approvals_by_operation ON approvals (operation_id);
CREATE INDEX grants_by_workspace ON grants (workspace_id);
