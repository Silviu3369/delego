-- Retrieval (M2 T2.13; architecture.md §13.4): passages of sources, indexed with FTS5.
--
-- A source gets the data class of what it holds, so retrieval can exclude what a run may not
-- read before anything is retrieved. Sources stored before this migration are INTERNAL, the
-- class of workspace documents. Passages are written once per source version; only the
-- latest version of an origin is ever searched.

ALTER TABLE sources ADD COLUMN data_class TEXT NOT NULL DEFAULT 'INTERNAL'
    CHECK (data_class IN ('PUBLIC', 'INTERNAL', 'CONFIDENTIAL', 'SECRET'));

CREATE TABLE passages (
    id         INTEGER PRIMARY KEY,
    source_id  TEXT NOT NULL REFERENCES sources (id),
    ordinal    INTEGER NOT NULL CHECK (ordinal >= 0),
    text       TEXT NOT NULL,
    UNIQUE (source_id, ordinal)
) STRICT;

-- External content: the text lives in `passages`; the index holds only what search needs.
CREATE VIRTUAL TABLE passages_fts USING fts5(
    text,
    content = 'passages',
    content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 2'
);
