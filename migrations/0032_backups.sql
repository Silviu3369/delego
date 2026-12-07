-- Backups (M7 T7.3; architecture.md §11.4; Silviu, 7 Dec 2026, T7.0).
--
-- One row per backup Core made, once its folder is complete (its manifest written last, then the
-- folder renamed from its temporary name). A backup copies the database at one instant, the
-- content that copy refers to and a manifest of every file's SHA-256 and size; never a key or a
-- token. Automatic and requested backups go in the data folder's `backups` (`in_data_folder` 1),
-- the last 7 kept; those made before an update or a migration the last 3; a backup written to a
-- folder the person chose is never removed by Delego. A removed backup keeps its row
-- (`removed_at`). The last check of a backup against its manifest is recorded: `checked_at` and
-- `problems_json`, a JSON list of what differs (empty: it verifies).

CREATE TABLE backups (
    id              TEXT PRIMARY KEY,
    kind            TEXT NOT NULL
                    CHECK (kind IN ('DAILY', 'REQUESTED', 'BEFORE_UPDATE', 'BEFORE_MIGRATION')),
    folder          TEXT NOT NULL,
    in_data_folder  INTEGER NOT NULL CHECK (in_data_folder IN (0, 1)),
    made_at         INTEGER NOT NULL,
    files           INTEGER NOT NULL CHECK (files >= 1),
    bytes           INTEGER NOT NULL CHECK (bytes >= 0),
    manifest_sha256 TEXT NOT NULL CHECK (length(manifest_sha256) = 64),
    checked_at      INTEGER,
    problems_json   TEXT,
    removed_at      INTEGER,
    CHECK ((checked_at IS NULL) = (problems_json IS NULL))
) STRICT;

CREATE INDEX backups_by_time ON backups (made_at);
