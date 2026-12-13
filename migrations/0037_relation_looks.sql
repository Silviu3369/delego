-- The person's look at a relation whose document has a newer version (M8 T8.7; ADR-035, 10).
--
-- A relation needs a look when a document it rests on got a newer version after the relation
-- was last decided for that document. The person's look ("still holds", in the native
-- confirmation) records, for each such document, the newest version the confirmation showed, and
-- when. The look clears that document's need until a version newer than the one shown is added,
-- compared by version, never by time. Each document counts on its own. A look is kept for the relation across its versions, and never
-- changes its tier, its sources or its class.

CREATE TABLE entity_relation_looks (
    relation_id   TEXT NOT NULL,                        -- the relation, across its versions
    workspace_id  TEXT NOT NULL REFERENCES workspaces (id),
    origin        TEXT NOT NULL,                        -- the document, across its versions
    source_id     TEXT NOT NULL REFERENCES sources (id),  -- its newest version the person saw
    looked_by     TEXT NOT NULL,
    looked_at     INTEGER NOT NULL,
    PRIMARY KEY (relation_id, source_id)
) STRICT;

CREATE INDEX entity_relation_looks_by_document ON entity_relation_looks (relation_id, origin);
