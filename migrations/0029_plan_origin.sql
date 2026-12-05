-- Who proposed a plan version (M6 T6.7; ADR-034 §1; Silviu, 5 Dec 2026).
--
-- A version is the person's (PERSON: written in Workflows or a file through `ctl`), a planning
-- agent's run's proposal from the person's goal, saved by the person (PLANNER, `origin_run_id`:
-- a run that succeeded and could read nothing), or a coordinator's proposed change to the plan
-- (COORDINATOR: its plan run, step and run). A proposal is a draft like any version: nothing
-- runs until the person approves a run of it in the native confirmation. A planning run's
-- proposal is saved once.

ALTER TABLE plans ADD COLUMN origin TEXT NOT NULL DEFAULT 'PERSON'
    CHECK (origin IN ('PERSON', 'PLANNER', 'COORDINATOR'));
ALTER TABLE plans ADD COLUMN origin_run_id TEXT REFERENCES runs (id);
ALTER TABLE plans ADD COLUMN origin_plan_run_id TEXT REFERENCES plan_runs (id);
ALTER TABLE plans ADD COLUMN origin_step TEXT;

CREATE UNIQUE INDEX plans_one_per_planning_run ON plans (origin_run_id) WHERE origin = 'PLANNER';
