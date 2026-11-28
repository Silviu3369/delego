-- The tools a routine version runs with (fourth independent review, 28 Nov 2026; M6).
--
-- A routine version records the tools its task resolves to when it is written, each with its
-- version, class, egress and the account or server it acts on with that one's destination
-- (`delego_ledger::StepTool`, JSON). Its native confirmation shows these, and a firing whose
-- task resolves to other tools (another version of the agent's skill enabled since) creates no
-- task and holds the routine, as a changed agent does. A version written before this migration
-- has none recorded (NULL): its next firing is held, and enabling it is refused, until the person
-- writes it again ("Take the agent as it is now") and enables it.

ALTER TABLE routines ADD COLUMN tools_json TEXT;
