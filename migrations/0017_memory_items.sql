-- Curated memory (M5 T5.7; ADR-017; architecture.md §13.2).
--
-- A model only proposes an item (the tool `memory.propose`): the exact statement, the passages
-- it rests on, the run that proposed it and whether that run was tainted. It becomes memory only
-- when the person keeps it, with who decided and when. A correction is a new version of the same
-- item (`memory_id`), kept by the person, and the old version is SUPERSEDED: never overwritten.
-- Stored statuses are PROPOSED, KEPT, REJECTED and SUPERSEDED; EXPIRED (a kept item past its
-- expiry) and REVIEW (a kept item citing a document that has a newer version, added after the
-- item was last decided) are derived when the item is read, never stored. Written by Core and by
-- the worker's `memory.propose`; every change is an event on the workspace stream.

CREATE TABLE memory_items (
    id               TEXT PRIMARY KEY,                  -- a MemoryItemId: this version
    memory_id        TEXT NOT NULL,                     -- the item, across its versions
    version          INTEGER NOT NULL CHECK (version >= 1),
    workspace_id     TEXT NOT NULL REFERENCES workspaces (id),
    statement        TEXT NOT NULL CHECK (length(statement) >= 1),
    sources_json     TEXT NOT NULL,                     -- [{"source_id", "passage"}]
    data_class       TEXT NOT NULL CHECK (data_class IN ('PUBLIC', 'INTERNAL', 'CONFIDENTIAL')),
    proposed_by_run  TEXT REFERENCES runs (id),
    proposal_key     TEXT UNIQUE,                       -- the proposing operation's key
    tainted          INTEGER NOT NULL CHECK (tainted IN (0, 1)),
    status           TEXT NOT NULL CHECK (status IN ('PROPOSED', 'KEPT', 'REJECTED', 'SUPERSEDED')),
    decided_by       TEXT,
    decided_at       INTEGER,
    expires_at       INTEGER,
    supersedes       TEXT REFERENCES memory_items (id),
    created_at       INTEGER NOT NULL,
    UNIQUE (memory_id, version),
    CHECK ((status = 'PROPOSED') = (decided_at IS NULL))
) STRICT;

CREATE INDEX memory_items_by_workspace ON memory_items (workspace_id, status);
