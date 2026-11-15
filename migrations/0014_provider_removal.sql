-- Removing a provider (M5 T5.20). A removed provider is gone for the person: it leaves every
-- list and choice, its models are disabled and it can never be enabled again. Its row stays,
-- with when it was removed: runs, events and qualifications name it by id, the history keeps the
-- endpoint its runs sent to, and its id is never taken again.

ALTER TABLE providers ADD COLUMN removed_at INTEGER;
