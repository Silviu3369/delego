-- A run's cancellation is never withdrawn, by any kind of write (twelfth independent review,
-- 30 Nov 2026; M6).
--
-- Migration 0024's trigger refused only an UPDATE that set the flag to 0. An UPDATE OR REPLACE
-- setting it to NULL (stored then as its default, 0), an INSERT OR REPLACE or REPLACE INTO of the
-- same run (the new row takes the default, 0), and a DELETE then INSERT all cleared it. These
-- triggers refuse each of them: an UPDATE that leaves the flag anything but 1, an INSERT of a run
-- whose id is a cancelled run's (it fires before REPLACE removes the old row), and the DELETE of
-- a cancelled run. No code writes a run in these ways today; the triggers keep it so.

DROP TRIGGER runs_cancel_is_final;

CREATE TRIGGER runs_cancel_is_final
BEFORE UPDATE OF cancel_requested ON runs
WHEN OLD.cancel_requested = 1 AND NEW.cancel_requested IS NOT 1
BEGIN
    SELECT RAISE(ABORT, 'a run''s cancellation is never withdrawn');
END;

CREATE TRIGGER runs_cancelled_never_replaced
BEFORE INSERT ON runs
WHEN EXISTS (SELECT 1 FROM runs WHERE id = NEW.id AND cancel_requested = 1)
BEGIN
    SELECT RAISE(ABORT, 'a run''s cancellation is never withdrawn');
END;

CREATE TRIGGER runs_cancelled_never_deleted
BEFORE DELETE ON runs
WHEN OLD.cancel_requested = 1
BEGIN
    SELECT RAISE(ABORT, 'a run''s cancellation is never withdrawn');
END;
