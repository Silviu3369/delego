-- Notes proposed as memory (M6 T6.8; ADR-034 §7; architecture.md §13.2; Silviu, 6 Dec 2026).
--
-- The person proposes a step's note as a memory candidate, from the plan run's page: only an
-- observation, with exactly the note's text. The candidate records the note it comes from
-- (`note_json`: its plan run, its number and its step), the run that wrote it as its proposing
-- run, that run's taint and the note's data class, and the passage the note rests on as its
-- source. It is a candidate under memory's rules (migration 0017): it becomes memory only when the
-- person keeps it. A note becomes at most one candidate: its `proposal_key` is the note's own.

ALTER TABLE memory_items ADD COLUMN note_json TEXT;  -- {"plan_run_id", "seq", "step_key"}, if any
