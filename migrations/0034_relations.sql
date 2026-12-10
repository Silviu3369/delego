-- The relationship view (M7 T7.13; architecture.md §17; ADR-020): what a run used, read and
-- made, found from Delego's own records, never proposed by a model.
--
-- A projection over the event log, not a database of its own: Core reads each event once, in
-- order, after `relations_progress.gseq`, and records here the relations its records state. Each
-- row is a fact some record already holds: a run's pinned skill and model (`run.created`), a
-- tool it called (`operation.dispatching`: a call allowed), a document version a read tool returned to it (that
-- operation's receipt), a document version a model call of it was given (`context.manifest`,
-- an included tool result naming its step), an output it wrote (`artifact.write`'s receipt and
-- the `artifacts` row) and the passages that output cites (its stored bytes, among those its run read), a routine's firing
-- (`routine.fired`, `routine.retried`) and a plan's step (the run's pinned plan). The relations
-- are recorded before a retention sweep deletes the receipts they come from, and stay after it,
-- like the context manifests: they name versions, never content.
--
-- Kept small so a neighbourhood of two steps reads few index pages (the target: 200 ms on a
-- database of 10,000 runs).

CREATE TABLE relations (
    workspace_id  TEXT NOT NULL REFERENCES workspaces (id),
    relation      TEXT NOT NULL CHECK (relation IN
                      ('USED_SKILL', 'CALLED_TOOL', 'USED_MODEL', 'RETRIEVED', 'INCLUDED',
                       'REFERS_TO', 'GENERATED_BY', 'TRIGGERED', 'HAD_STEP')),
    from_kind     TEXT NOT NULL,
    from_id       TEXT NOT NULL,
    to_kind       TEXT NOT NULL,
    to_id         TEXT NOT NULL,
    -- With `to_id`, what names the target: a tool's version, a provider's model; '' otherwise.
    to_detail     TEXT NOT NULL DEFAULT '',
    -- The account or tool server a tool was called through; '' otherwise.
    via           TEXT NOT NULL DEFAULT '',
    -- The data class of each end that has one: a run's, a document version's, an output's run's.
    from_class    TEXT CHECK (from_class IN ('PUBLIC', 'INTERNAL', 'CONFIDENTIAL', 'SECRET')),
    to_class      TEXT CHECK (to_class IN ('PUBLIC', 'INTERNAL', 'CONFIDENTIAL', 'SECRET')),
    -- When the record that states it was made (its event's time), UTC milliseconds.
    at            INTEGER NOT NULL,
    PRIMARY KEY (relation, from_id, to_id, to_detail, via),
    -- Each relation joins the kinds architecture.md §17 names, in its direction.
    CHECK (CASE relation
               WHEN 'USED_SKILL'   THEN from_kind = 'RUN' AND to_kind = 'SKILL'
               WHEN 'CALLED_TOOL'  THEN from_kind = 'RUN' AND to_kind = 'TOOL'
               WHEN 'USED_MODEL'   THEN from_kind = 'RUN' AND to_kind = 'MODEL'
               WHEN 'RETRIEVED'    THEN from_kind = 'RUN' AND to_kind = 'DOCUMENT'
               WHEN 'INCLUDED'     THEN from_kind = 'RUN' AND to_kind = 'DOCUMENT'
               WHEN 'REFERS_TO'    THEN from_kind = 'ARTIFACT' AND to_kind = 'DOCUMENT'
               WHEN 'GENERATED_BY' THEN from_kind = 'ARTIFACT' AND to_kind = 'RUN'
               WHEN 'TRIGGERED'    THEN from_kind = 'ROUTINE' AND to_kind = 'RUN'
               WHEN 'HAD_STEP'     THEN from_kind = 'PLAN_RUN' AND to_kind = 'RUN'
               ELSE 0
           END),
    -- A class is known exactly for the ends that have one.
    CHECK ((from_class IS NULL) = (from_kind NOT IN ('RUN', 'ARTIFACT', 'DOCUMENT'))),
    CHECK ((to_class IS NULL) = (to_kind NOT IN ('RUN', 'ARTIFACT', 'DOCUMENT')))
) STRICT, WITHOUT ROWID;

-- An item's relations either way, one relation at a time, newest first: many of one relation
-- never push the others out.
CREATE INDEX relations_from ON relations (workspace_id, from_id, relation, at);
CREATE INDEX relations_to ON relations (workspace_id, to_id, to_detail, relation, at);

-- How far the projection has read the event log: the last `events.gseq` it took into account.
CREATE TABLE relations_progress (
    one   INTEGER PRIMARY KEY CHECK (one = 1),
    gseq  INTEGER NOT NULL CHECK (gseq >= 0)
) STRICT;
