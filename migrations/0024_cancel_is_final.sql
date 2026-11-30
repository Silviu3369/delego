-- A run's cancellation is never withdrawn (eleventh independent review, 30 Nov 2026; M6).
--
-- The worker closes a run whose cancellation was asked for even while the approved tools of the
-- tool servers cannot be read, with a registry that lacks them: the engine closes such a run
-- before any step, so none of its calls reaches the dispatcher. That holds only while the flag,
-- once set, stays set. Until now only the code's one write (`request_cancel`) kept it so; this
-- trigger refuses any change that would clear it.

CREATE TRIGGER runs_cancel_is_final
BEFORE UPDATE OF cancel_requested ON runs
WHEN OLD.cancel_requested = 1 AND NEW.cancel_requested = 0
BEGIN
    SELECT RAISE(ABORT, 'a run''s cancellation is never withdrawn');
END;
