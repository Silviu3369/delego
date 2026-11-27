-- Notes of a plan run (M6 T6.3; ADR-034 §7).
--
-- A step's run may post a typed note to its plan run through `note.post`: an observation (with
-- the passage it rests on, if any), a question or a blocker, bounded in size. A note is signed by
-- the step and the run that posted it, and carries that run's data class. It is shown to the
-- plan's other steps only as data, never as an instruction, and only to a step whose class
-- reaches its own. A note starts no step, changes no plan and authorises nothing. Notes stay with
-- their plan run after it ends and are never shown to another plan (Silviu, 27 Nov 2026).
-- Written by the ledger only, for the step's own running run; each is an event on the plan run's
-- stream. `idempotency_key` is the posting operation's: the same call re-sent after a lost answer
-- is the same note.

CREATE TABLE plan_notes (
    plan_run_id   TEXT NOT NULL REFERENCES plan_runs (id),
    seq           INTEGER NOT NULL CHECK (seq >= 1),   -- the note's place in its plan run
    step_key      TEXT NOT NULL,
    run_id        TEXT NOT NULL REFERENCES runs (id),
    kind          TEXT NOT NULL CHECK (kind IN ('OBSERVATION', 'QUESTION', 'BLOCKER')),
    text          TEXT NOT NULL CHECK (length(text) >= 1),
    passage_json  TEXT,                                -- {"source_id", "passage"}, if any
    data_class    TEXT NOT NULL,
    idempotency_key TEXT NOT NULL UNIQUE,
    created_at    INTEGER NOT NULL,
    PRIMARY KEY (plan_run_id, seq)
) STRICT;
