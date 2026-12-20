-- Sources that sync (M9 T9.5; ADR-036): one folder of one branch of an account's repository, kept
-- as documents.
--
-- `sources` (migration 0005) has held document versions since M2 and keeps its name; a source
-- that syncs is a `sync_sources` row. Each kept file is a document with the origin
-- `sync:<source id>/<path in the folder>`, versioned in `sources` as every document is. No token
-- is in any column: a source names its account, and the account names its token in Windows
-- Credential Manager. Every change is an event on the workspace stream, in the transaction that
-- makes it.

CREATE TABLE sync_sources (
    id                 TEXT PRIMARY KEY,
    workspace_id       TEXT NOT NULL REFERENCES workspaces (id),
    name               TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
    -- What it reads: none of these ever changes; the person removes it and adds another (1).
    account_id         TEXT NOT NULL REFERENCES accounts (id),
    branch             TEXT NOT NULL CHECK (length(branch) BETWEEN 1 AND 255),
    folder             TEXT NOT NULL,              -- '' is the repository's root
    data_class         TEXT NOT NULL CHECK (data_class IN ('PUBLIC', 'INTERNAL', 'CONFIDENTIAL')),
    added_by           TEXT NOT NULL,
    added_at           INTEGER NOT NULL,
    -- The service's own id of the repository, recorded by the first sync that saw it (3).
    repository_id      TEXT,
    -- The state of the last complete sync, written only by the transaction that closes one (9).
    commit_id          TEXT CHECK (length(commit_id) = 40),
    tree_id            TEXT CHECK (length(tree_id) = 40),
    etag               TEXT,
    removed_by         TEXT,
    removed_at         INTEGER,
    CHECK ((removed_at IS NULL) = (removed_by IS NULL))
) STRICT;

-- What stops every sync of an account before its first request (11): the service limits and
-- refuses a token, not a folder. An account nothing ever stopped has no row.
CREATE TABLE sync_accounts (
    account_id       TEXT PRIMARY KEY REFERENCES accounts (id),
    waits_for_token  INTEGER NOT NULL DEFAULT 0 CHECK (waits_for_token IN (0, 1)),
    not_before       INTEGER,
    -- Rate limits since a sync of the account was last complete: what doubles the wait.
    limits_in_a_row  INTEGER NOT NULL DEFAULT 0 CHECK (limits_in_a_row >= 0)
) STRICT;

-- One row per sync, committed before its first request (2) and closed with what it did.
CREATE TABLE syncs (
    id              TEXT PRIMARY KEY,
    sync_source_id  TEXT NOT NULL REFERENCES sync_sources (id),
    workspace_id    TEXT NOT NULL REFERENCES workspaces (id),
    number          INTEGER NOT NULL CHECK (number >= 1),   -- of this source, from 1
    started_by      TEXT NOT NULL CHECK (started_by IN ('ADDED', 'ON_DEMAND', 'ROUTINE')),
    status          TEXT NOT NULL CHECK (status IN ('RUNNING', 'COMPLETE', 'INCOMPLETE')),
    found           TEXT CHECK (found IN ('NOT_MODIFIED', 'SAME_FOLDER', 'CHANGED')),
    because         TEXT,                                   -- why it is incomplete
    detail          TEXT,
    -- Whether it saw the source's repository (3): before that it keeps no file and is not complete.
    saw_repository  INTEGER NOT NULL DEFAULT 0 CHECK (saw_repository IN (0, 1)),
    -- Whether the person entered a new token for its account while it ran: then a failure of the
    -- old token does not make the account wait for one (11).
    new_token       INTEGER NOT NULL DEFAULT 0 CHECK (new_token IN (0, 1)),
    commit_id       TEXT CHECK (length(commit_id) = 40),    -- what a complete sync read
    skipped_json    TEXT,                                   -- what a whole listing left out
    started_at      INTEGER NOT NULL,
    ended_at        INTEGER,
    UNIQUE (sync_source_id, number),
    CHECK ((status = 'RUNNING') = (ended_at IS NULL)),
    CHECK ((status = 'COMPLETE') = (found IS NOT NULL)),
    CHECK ((status = 'INCOMPLETE') = (because IS NOT NULL))
) STRICT;

-- At most one sync of a source runs at a time (10).
CREATE UNIQUE INDEX syncs_one_running ON syncs (sync_source_id) WHERE status = 'RUNNING';

-- The files of a source whose bytes were read: what tells the next sync which to read (3).
CREATE TABLE synced_files (
    sync_source_id   TEXT NOT NULL REFERENCES sync_sources (id),
    path             TEXT NOT NULL,
    blob_id          TEXT CHECK (length(blob_id) = 40),          -- its document's latest version
    refused_blob_id  TEXT CHECK (length(refused_blob_id) = 40),  -- last read and skipped: no text
    PRIMARY KEY (sync_source_id, path),
    CHECK (blob_id IS NOT NULL OR refused_blob_id IS NOT NULL)
) STRICT;

-- The removed mark of a document (7): it is removed while a row of its origin has not returned.
-- Each removal has an id of its own, so the person's look is at one removal and never at a
-- later one.
CREATE TABLE document_removals (
    id              TEXT PRIMARY KEY,
    workspace_id    TEXT NOT NULL REFERENCES workspaces (id),
    origin          TEXT NOT NULL,
    sync_source_id  TEXT NOT NULL REFERENCES sync_sources (id),
    reason          TEXT NOT NULL CHECK (reason IN (
                        'GONE', 'TOO_LARGE', 'NOT_UTF8', 'LINK', 'SUBMODULE', 'REFUSED_NAME',
                        'SAME_BUT_CASE', 'SOURCE_REMOVED')),
    removed_at      INTEGER NOT NULL,
    returned_at     INTEGER
) STRICT;

CREATE UNIQUE INDEX document_removals_now ON document_removals (workspace_id, origin)
    WHERE returned_at IS NULL;

-- What each sync changed: a file back with other content has two rows, `BACK` and `VERSION`.
CREATE TABLE sync_changes (
    sync_id     TEXT NOT NULL REFERENCES syncs (id),
    path        TEXT NOT NULL,
    change      TEXT NOT NULL CHECK (change IN ('NEW', 'VERSION', 'BACK', 'REMOVED')),
    source_id   TEXT NOT NULL REFERENCES sources (id),  -- its document's latest version then
    removal_id  TEXT REFERENCES document_removals (id),
    PRIMARY KEY (sync_id, path, change),
    CHECK ((change IN ('BACK', 'REMOVED')) = (removal_id IS NOT NULL))
) STRICT;

-- The removals a decision of the person covers (8): those its confirmation showed, of a relation
-- or of a memory item, each across its versions. Recorded, never compared by time, so a clock
-- that went back hides no removal.
CREATE TABLE removals_seen (
    removal_id    TEXT NOT NULL REFERENCES document_removals (id),
    item_kind     TEXT NOT NULL CHECK (item_kind IN ('RELATION', 'MEMORY')),
    item_id       TEXT NOT NULL,
    workspace_id  TEXT NOT NULL REFERENCES workspaces (id),
    seen_by       TEXT NOT NULL,
    seen_at       INTEGER NOT NULL,
    PRIMARY KEY (removal_id, item_kind, item_id)
) STRICT;
