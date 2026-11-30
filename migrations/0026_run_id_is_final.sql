-- A run's id never changes (thirteenth independent review, 30 Nov 2026; M6).
--
-- Migration 0025 refuses every write that would clear a run's cancellation except one: an
-- UPDATE OR REPLACE that gives another run a cancelled run's id. The other run's row then
-- replaces the cancelled one, and the implicit delete of REPLACE fires no DELETE trigger. No code
-- changes a run's id; this trigger refuses it, so a cancelled run can be neither moved nor
-- replaced this way.

CREATE TRIGGER runs_id_is_final
BEFORE UPDATE OF id ON runs
WHEN NEW.id IS NOT OLD.id
BEGIN
    SELECT RAISE(ABORT, 'a run''s id never changes');
END;
