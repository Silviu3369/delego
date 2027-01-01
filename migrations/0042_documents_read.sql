-- Documents a reader read (M10 T10.7; ADR-037, 9 and 10): PDF, Word and Excel files.
--
-- A version of such a document is its original together with its reading. The original stays in
-- `sources`, by its SHA-256, as every document's. The reading is content of its own: what the
-- reader answered, byte for byte, so that it passes the same check each time it is opened.
--
-- SQLite cannot change a CHECK constraint in place, so `document_removals` is rebuilt as
-- migrations 0012, 0028 and 0039 rebuild their tables: a new table, every row copied, the old one
-- dropped, the new one renamed, its index made again. Foreign keys are off while migrations run,
-- and `PRAGMA foreign_key_check` runs before the commit.

-- By which way a version came. Until now only a file from outside was untrusted, and a mark said
-- both; a file that was read is untrusted also when the person added it.
ALTER TABLE sources ADD COLUMN way TEXT NOT NULL DEFAULT 'ADDED'
    CHECK (way IN ('ADDED', 'INBOX', 'SYNCED') AND (way = 'ADDED' OR taint = 1));
UPDATE sources SET way = CASE WHEN origin LIKE 'sync:%' THEN 'SYNCED' ELSE 'INBOX' END
WHERE taint = 1;

-- The reading of the same bytes is looked for by them.
CREATE INDEX sources_by_content ON sources (workspace_id, sha256);

-- One row for each version that was read, written in the transaction that makes the version.
CREATE TABLE readings (
    source_id    TEXT PRIMARY KEY REFERENCES sources (id),
    sha256       BLOB NOT NULL CHECK (length(sha256) = 32),    -- of the kept reading
    size         INTEGER NOT NULL CHECK (size > 0),
    format       TEXT NOT NULL CHECK (format IN ('PDF', 'WORD', 'EXCEL')),
    reader       TEXT NOT NULL CHECK (length(reader) >= 1),    -- the version that read it
    unread_json  TEXT NOT NULL                                 -- what the file holds beside it
) STRICT;

-- Where a passage of a read file stands, how a person sees it, and the whole words of those its
-- lines cut: the search finds them, the text stays as the page shows it.
ALTER TABLE passages ADD COLUMN place_json TEXT;
ALTER TABLE passages ADD COLUMN marks TEXT CHECK (marks <> '');
ALTER TABLE passages ADD COLUMN whole_words TEXT CHECK (whole_words <> '');

DROP TABLE passages_fts;
CREATE VIRTUAL TABLE passages_fts USING fts5(
    text,
    whole_words,
    content = 'passages',
    content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 2'
);
INSERT INTO passages_fts (passages_fts) VALUES ('rebuild');

-- One more reason: the reader refused the file (`NOT_READ`), with its refusal.
CREATE TABLE document_removals_new (
    id              TEXT PRIMARY KEY,
    workspace_id    TEXT NOT NULL REFERENCES workspaces (id),
    origin          TEXT NOT NULL,
    sync_source_id  TEXT NOT NULL REFERENCES sync_sources (id),
    reason          TEXT NOT NULL CHECK (reason IN (
                        'GONE', 'TOO_LARGE', 'NOT_UTF8', 'LINK', 'SUBMODULE', 'REFUSED_NAME',
                        'SAME_BUT_CASE', 'SOURCE_REMOVED', 'NOT_READ')),
    removed_at      INTEGER NOT NULL,
    returned_at     INTEGER,
    refusal_json    TEXT,
    CHECK ((reason = 'NOT_READ') = (refusal_json IS NOT NULL))
) STRICT;

INSERT INTO document_removals_new
    (id, workspace_id, origin, sync_source_id, reason, removed_at, returned_at)
SELECT id, workspace_id, origin, sync_source_id, reason, removed_at, returned_at
FROM document_removals;

DROP TABLE document_removals;
ALTER TABLE document_removals_new RENAME TO document_removals;

CREATE UNIQUE INDEX document_removals_now ON document_removals (workspace_id, origin)
    WHERE returned_at IS NULL;

-- Why the bytes last refused were refused, and by which reader: another version of it reads them
-- again. Both stay NULL for a file that is no text.
ALTER TABLE synced_files ADD COLUMN refusal_json TEXT;
ALTER TABLE synced_files ADD COLUMN refused_reader TEXT
    CHECK ((refused_reader IS NULL) = (refusal_json IS NULL));
