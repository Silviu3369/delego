-- A run's rowid never changes, and no write takes a cancelled run's rowid (fourteenth
-- independent review, 30 Nov 2026; M6).
--
-- `runs` has, besides its id, the rowid SQLite keeps for every table not declared WITHOUT
-- ROWID; it is unique too. A REPLACE that met a cancelled run on its rowid (an UPDATE OR REPLACE
-- setting another run's rowid, an INSERT OR REPLACE naming that rowid) deleted the cancelled run
-- without firing any DELETE trigger. No code writes a run's rowid; these triggers refuse it. The
-- rowid also orders a task's runs (its latest run), so it is kept as it was written.

CREATE TRIGGER runs_rowid_is_final
BEFORE UPDATE ON runs
WHEN NEW.rowid IS NOT OLD.rowid
BEGIN
    SELECT RAISE(ABORT, 'a run''s rowid never changes');
END;

CREATE TRIGGER runs_cancelled_rowid_never_replaced
BEFORE INSERT ON runs
WHEN EXISTS (SELECT 1 FROM runs WHERE rowid = NEW.rowid AND cancel_requested = 1)
BEGIN
    SELECT RAISE(ABORT, 'a run''s cancellation is never withdrawn');
END;
