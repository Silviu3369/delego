-- The documents a run read whole and said state no relation (M9 T9.12; ADR-035, 6).
--
-- A model's word, kept so that the person sees which documents stayed without proposals. It is no
-- knowledge: it changes no relation, tier, look or import, and no tool reads it. The ledger
-- records it only for a document version the run may read, every passage of which the run's own
-- read tools returned to it, and on which no relation or merge that run proposed rests. Its class
-- is the highest of the document's and its run's. "No relation" means none of the kinds of the
-- schema enabled then, whose digest is kept. A row is one call that said it, `proposal_key` its
-- key, so that each such call, sent again, answers what it did, whatever became of the document
-- or the schema since. Said again by the same run of the same schema's kinds, it is the same word:
-- only its first call has an event.
--
-- Whether a document is listed is read, never stored: a relation or a merge resting on it, a newer
-- version, its removal, or another schema enabled takes it off the list.

CREATE TABLE no_relations_found (
    workspace_id  TEXT NOT NULL REFERENCES workspaces (id),
    source_id     TEXT NOT NULL REFERENCES sources (id),
    run_id        TEXT NOT NULL REFERENCES runs (id),
    data_class    TEXT NOT NULL CHECK (data_class IN ('PUBLIC', 'INTERNAL', 'CONFIDENTIAL')),
    schema_digest TEXT NOT NULL,
    proposal_key  TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    PRIMARY KEY (source_id, run_id, schema_digest, proposal_key)
) STRICT;

CREATE INDEX no_relations_found_by_workspace ON no_relations_found (workspace_id, created_at);
CREATE INDEX no_relations_found_by_run ON no_relations_found (run_id);
