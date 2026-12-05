-- A coordinator's proposed change to its plan (M6 T6.7; ADR-034 §8; Silviu, 5 Dec 2026: a new
-- version). The coordinator's move PROPOSE records the whole proposed plan, as its model wrote
-- it, PENDING; Core then checks it as any version the person writes and either saves it as the
-- plan's next version, a draft that records who proposed it (`plans.origin` COORDINATOR), or
-- refuses it with the reason. The plan run in progress is never changed: it goes on with the
-- version the person approved. At most 3 proposals per plan run, each at most a plan version's
-- size. `data_class` is the class of the coordinator's run that proposed it: no step of the
-- proposal is saved below it (independent review of T6.7, finding 1; changed before any data
-- folder outside the tests had this migration).
--
-- `plan_moves` is rebuilt for the new kind's CHECK, as migration 0028 did; no index, view or
-- trigger uses it.

CREATE TABLE plan_moves_new (
    plan_run_id      TEXT NOT NULL REFERENCES plan_runs (id),
    seq              INTEGER NOT NULL CHECK (seq >= 1),
    by_step          TEXT NOT NULL,
    run_id           TEXT NOT NULL REFERENCES runs (id),
    kind             TEXT NOT NULL CHECK (kind IN
                         ('REWORK', 'MARK', 'STOP', 'NEXT', 'ADD_ITEM', 'PROPOSE')),
    target           TEXT,                          -- the step or issue it concerns
    detail_json      TEXT NOT NULL,
    idempotency_key  TEXT NOT NULL UNIQUE,
    created_at       INTEGER NOT NULL,
    PRIMARY KEY (plan_run_id, seq)
) STRICT;

INSERT INTO plan_moves_new
    (plan_run_id, seq, by_step, run_id, kind, target, detail_json, idempotency_key, created_at)
SELECT plan_run_id, seq, by_step, run_id, kind, target, detail_json, idempotency_key, created_at
FROM plan_moves;

DROP TABLE plan_moves;

ALTER TABLE plan_moves_new RENAME TO plan_moves;

CREATE TABLE plan_proposals (
    plan_run_id      TEXT NOT NULL REFERENCES plan_runs (id),
    seq              INTEGER NOT NULL CHECK (seq >= 1),
    by_step          TEXT NOT NULL,                 -- the coordinator step that proposed it
    run_id           TEXT NOT NULL REFERENCES runs (id),
    definition_json  TEXT NOT NULL,                 -- the plan its model wrote: data
    data_class       TEXT NOT NULL,                 -- the class of the run that proposed it
    status           TEXT NOT NULL CHECK (status IN ('PENDING', 'SAVED', 'REFUSED')),
    version          INTEGER,                       -- the version it became
    reason           TEXT,                          -- why Core refused it
    created_at       INTEGER NOT NULL,
    decided_at       INTEGER,
    PRIMARY KEY (plan_run_id, seq),
    CHECK ((status = 'PENDING') = (decided_at IS NULL)),
    CHECK ((status = 'SAVED') = (version IS NOT NULL)),
    CHECK ((status = 'REFUSED') = (reason IS NOT NULL))
) STRICT;
