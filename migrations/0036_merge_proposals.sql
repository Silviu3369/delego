-- A run's proposal that two entities are one (M8 T8.6; ADR-035, 6 and 9).
--
-- A model may propose a merge, never make one: only the person merges, in the native
-- confirmation (`entity_merges`). A proposal names the two entities as the run named them, rests
-- on passages one of the run's own read tools returned to it, and has the highest class of those
-- passages and at least its run's. It is marked tainted when its run read untrusted content. The
-- same operation's proposal sent again is the same proposal (`proposal_key`).
--
-- It also makes a proposed name its run's own statement: two runs that propose one name from one
-- passage, maybe of two classes or one tainted, make two statements of it. Before, the second
-- run's was taken for the first's, and a name a CONFIDENTIAL run proposed first stayed hidden
-- from an INTERNAL run that proposed it from an INTERNAL passage.

DROP INDEX entity_names_once;
CREATE UNIQUE INDEX entity_names_once ON entity_names
    (entity_id, name, tier, source_id, COALESCE(source_row, -1), COALESCE(passage, -1),
     COALESCE(proposed_by_run, ''));

CREATE TABLE merge_proposals (
    id               TEXT PRIMARY KEY,                  -- a MergeProposalId
    workspace_id     TEXT NOT NULL REFERENCES workspaces (id),
    one_entity       TEXT NOT NULL REFERENCES entities (id),
    other_entity     TEXT NOT NULL REFERENCES entities (id),
    data_class       TEXT NOT NULL CHECK (data_class IN ('PUBLIC', 'INTERNAL', 'CONFIDENTIAL')),
    proposed_by_run  TEXT NOT NULL REFERENCES runs (id),
    proposal_key     TEXT NOT NULL UNIQUE,              -- the proposing operation's key
    tainted          INTEGER NOT NULL CHECK (tainted IN (0, 1)),
    -- PROPOSED until the person merges the two (MERGED) or rejects the proposal (REJECTED).
    status           TEXT NOT NULL CHECK (status IN ('PROPOSED', 'MERGED', 'REJECTED')),
    decided_by       TEXT,
    decided_at       INTEGER,
    schema_digest    TEXT NOT NULL,
    created_at       INTEGER NOT NULL,
    CHECK (one_entity <> other_entity),
    CHECK ((status = 'PROPOSED') = (decided_by IS NULL)),
    CHECK ((decided_by IS NULL) = (decided_at IS NULL))
) STRICT;

CREATE INDEX merge_proposals_by_workspace ON merge_proposals (workspace_id, status);

-- The passages a merge proposal rests on: at most 10, each once.
CREATE TABLE merge_proposal_sources (
    proposal_id  TEXT NOT NULL REFERENCES merge_proposals (id),
    source_id    TEXT NOT NULL REFERENCES sources (id),
    passage      INTEGER NOT NULL CHECK (passage >= 0),
    PRIMARY KEY (proposal_id, source_id, passage)
) STRICT;

CREATE INDEX merge_proposal_sources_by_source ON merge_proposal_sources (source_id);
