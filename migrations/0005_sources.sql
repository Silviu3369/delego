-- Sources (M2 T2.12; architecture.md §11.2, §13.1): versioned inputs such as workspace documents,
-- stored by content hash like artifacts. A new version exists only when the content changes;
-- ingesting the same bytes again from the same origin returns the existing version. The row is
-- written only after the bytes are in place (`staging → hash → validate → atomic rename → row`),
-- so no row ever refers to incomplete bytes.

CREATE TABLE sources (
    id            TEXT PRIMARY KEY,
    workspace_id  TEXT NOT NULL REFERENCES workspaces (id),
    -- Where it came from: `file:<path the user chose>`, later `url:<address>`.
    origin        TEXT NOT NULL,
    version       INTEGER NOT NULL CHECK (version >= 1),
    sha256        BLOB NOT NULL CHECK (length(sha256) = 32),
    media_type    TEXT NOT NULL,
    size          INTEGER NOT NULL CHECK (size >= 0),
    taint         INTEGER NOT NULL CHECK (taint IN (0, 1)),
    fetched_at    INTEGER NOT NULL,
    UNIQUE (workspace_id, origin, version)
) STRICT;
