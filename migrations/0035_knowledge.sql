-- The entity layer (M8 T8.4; ADR-035; architecture.md §13.5): an organization's entities, their
-- names and the relations between them, in three tiers, each resting on the sources that state it.
--
-- Records, not a database of their own. Kinds are data: a workspace's knowledge schemas declare
-- them, and every record keeps the schema version it was made under. No kind of a workload's
-- schema appears here or in the core crates (gate Q22).
--
-- - A name is stated by exactly one source: a row of a table the person imported (SOURCE) or a
--   passage a run read (INFERRED). Its data class is its source's, and an INFERRED one at least
--   its run's. An entity is visible to a run only through names at most the run's class.
-- - An entity's names all normalize to the same text (Unicode NFC, trimmed, lower case):
--   `entities.normalized_name`, unique per workspace and kind. Two spellings stay two entities
--   until the person merges them; a merge is a row of `entity_merges`, and undoing it keeps it.
-- - A relation is versioned: a correction or a confirmation is a new version of the same relation,
--   and the old version is SUPERSEDED, never overwritten. A version rests on 1 to 10 sources; its
--   data class is the highest of theirs, and an INFERRED one at least its run's.
-- - Nothing SECRET is ever stored here. Every change is an event on the workspace stream, in the
--   same transaction. Retention never deletes these records: they are curated, not a run's content.

CREATE TABLE knowledge_schemas (
    workspace_id  TEXT NOT NULL REFERENCES workspaces (id),
    -- SHA-256 of the exact file, lower-case hex: what the person enables.
    digest        TEXT NOT NULL CHECK (length(digest) = 64),
    name          TEXT NOT NULL,
    version       INTEGER NOT NULL CHECK (version >= 1),
    -- The file as added, checked when it was added.
    content       TEXT NOT NULL,
    added_at      INTEGER NOT NULL,
    enabled       INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    enabled_by    TEXT,
    enabled_at    INTEGER,
    PRIMARY KEY (workspace_id, digest),
    CHECK ((enabled = 0) OR (enabled_by IS NOT NULL AND enabled_at IS NOT NULL))
) STRICT;

-- One version is enabled at a time in a workspace.
CREATE UNIQUE INDEX knowledge_schemas_enabled ON knowledge_schemas (workspace_id) WHERE enabled = 1;

CREATE TABLE entities (
    id               TEXT PRIMARY KEY,                  -- an EntityId
    workspace_id     TEXT NOT NULL REFERENCES workspaces (id),
    kind             TEXT NOT NULL,
    -- What every name of this entity normalizes to: its identity within its kind.
    normalized_name  TEXT NOT NULL CHECK (length(normalized_name) >= 1),
    schema_digest    TEXT NOT NULL,
    created_at       INTEGER NOT NULL,
    UNIQUE (workspace_id, kind, normalized_name),
    FOREIGN KEY (workspace_id, schema_digest) REFERENCES knowledge_schemas (workspace_id, digest)
) STRICT;

CREATE TABLE entity_names (
    id               TEXT PRIMARY KEY,                  -- an EntityNameId
    entity_id        TEXT NOT NULL REFERENCES entities (id),
    -- The name as its source writes it (trimmed).
    name             TEXT NOT NULL CHECK (length(name) >= 1),
    tier             TEXT NOT NULL CHECK (tier IN ('SOURCE', 'INFERRED', 'CONFIRMED')),
    data_class       TEXT NOT NULL CHECK (data_class IN ('PUBLIC', 'INTERNAL', 'CONFIDENTIAL')),
    source_id        TEXT NOT NULL REFERENCES sources (id),
    source_row       INTEGER CHECK (source_row >= 2),   -- row 1 is a table's header
    passage          INTEGER CHECK (passage >= 0),
    proposed_by_run  TEXT REFERENCES runs (id),
    tainted          INTEGER NOT NULL CHECK (tainted IN (0, 1)),
    created_at       INTEGER NOT NULL,
    -- A row or a passage, never both.
    CHECK ((source_row IS NULL) <> (passage IS NULL)),
    -- SOURCE only from a row, with no run; INFERRED only from a passage a run read.
    CHECK (tier <> 'SOURCE' OR (source_row IS NOT NULL AND proposed_by_run IS NULL)),
    CHECK (tier <> 'INFERRED' OR (passage IS NOT NULL AND proposed_by_run IS NOT NULL))
) STRICT;

-- The same statement of a name is recorded once.
CREATE UNIQUE INDEX entity_names_once ON entity_names
    (entity_id, name, tier, source_id, COALESCE(source_row, -1), COALESCE(passage, -1));
CREATE INDEX entity_names_by_source ON entity_names (source_id);

CREATE TABLE entity_relations (
    id               TEXT PRIMARY KEY,                  -- an EntityRelationId: this version
    relation_id      TEXT NOT NULL,                     -- the relation, across its versions
    version          INTEGER NOT NULL CHECK (version >= 1),
    workspace_id     TEXT NOT NULL REFERENCES workspaces (id),
    kind             TEXT NOT NULL,
    from_entity      TEXT NOT NULL REFERENCES entities (id),
    to_entity        TEXT NOT NULL REFERENCES entities (id),
    tier             TEXT NOT NULL CHECK (tier IN ('SOURCE', 'INFERRED', 'CONFIRMED')),
    status           TEXT NOT NULL CHECK (status IN ('CURRENT', 'REJECTED', 'SUPERSEDED')),
    data_class       TEXT NOT NULL CHECK (data_class IN ('PUBLIC', 'INTERNAL', 'CONFIDENTIAL')),
    schema_digest    TEXT NOT NULL,
    proposed_by_run  TEXT REFERENCES runs (id),
    proposal_key     TEXT UNIQUE,                       -- the proposing operation's key
    tainted          INTEGER NOT NULL CHECK (tainted IN (0, 1)),
    -- A correction: the words are the person's.
    by_person        INTEGER NOT NULL CHECK (by_person IN (0, 1)),
    decided_by       TEXT,
    decided_at       INTEGER,
    supersedes       TEXT REFERENCES entity_relations (id),
    created_at       INTEGER NOT NULL,
    UNIQUE (relation_id, version),
    CHECK (from_entity <> to_entity),
    -- SOURCE: from an import the person confirmed, with no run.
    CHECK (tier <> 'SOURCE' OR (proposed_by_run IS NULL AND by_person = 0 AND decided_at IS NOT NULL)),
    -- INFERRED: a run's proposal, never the person's words.
    CHECK (tier <> 'INFERRED' OR (proposed_by_run IS NOT NULL AND by_person = 0)),
    -- CONFIRMED: always the person's decision.
    CHECK (tier <> 'CONFIRMED' OR (decided_by IS NOT NULL AND decided_at IS NOT NULL)),
    CHECK ((status = 'CURRENT' AND tier = 'INFERRED') OR decided_at IS NOT NULL),
    FOREIGN KEY (workspace_id, schema_digest) REFERENCES knowledge_schemas (workspace_id, digest)
) STRICT;

-- At most one current version of a relation.
CREATE UNIQUE INDEX entity_relations_current ON entity_relations (relation_id) WHERE status = 'CURRENT';
CREATE INDEX entity_relations_from ON entity_relations (workspace_id, from_entity, status);
CREATE INDEX entity_relations_to ON entity_relations (workspace_id, to_entity, status);

CREATE TABLE entity_relation_sources (
    relation_version TEXT NOT NULL REFERENCES entity_relations (id),
    source_id        TEXT NOT NULL REFERENCES sources (id),
    source_row       INTEGER CHECK (source_row >= 2),
    passage          INTEGER CHECK (passage >= 0),
    CHECK ((source_row IS NULL) <> (passage IS NULL))
) STRICT;

CREATE UNIQUE INDEX entity_relation_sources_once ON entity_relation_sources
    (relation_version, source_id, COALESCE(source_row, -1), COALESCE(passage, -1));
CREATE INDEX entity_relation_sources_by_source ON entity_relation_sources (source_id);

CREATE TABLE entity_merges (
    id            TEXT PRIMARY KEY,                     -- an EntityMergeId
    workspace_id  TEXT NOT NULL REFERENCES workspaces (id),
    kept          TEXT NOT NULL REFERENCES entities (id),
    merged        TEXT NOT NULL REFERENCES entities (id),
    merged_by     TEXT NOT NULL,
    merged_at     INTEGER NOT NULL,
    undone_by     TEXT,
    undone_at     INTEGER,
    CHECK (kept <> merged),
    CHECK ((undone_by IS NULL) = (undone_at IS NULL))
) STRICT;

-- An entity is merged into at most one other at a time.
CREATE UNIQUE INDEX entity_merges_active ON entity_merges (merged) WHERE undone_at IS NULL;
CREATE INDEX entity_merges_kept ON entity_merges (kept) WHERE undone_at IS NULL;
