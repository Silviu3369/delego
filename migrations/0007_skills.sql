-- Skills (M2 T2.15; architecture.md §12): packages pinned by digest, with their files, and
-- their lifecycle IMPORTED → VALIDATED → ENABLED → DEPRECATED / REVOKED.
--
-- A package is stored whole when it is imported, so a later change to the folder it came from
-- changes nothing here: changed content is a new digest, a new row, and needs validating and
-- enabling again. A row's files never change. At most one version of a skill is ENABLED.

CREATE TABLE skills (
    digest         TEXT PRIMARY KEY CHECK (length(digest) = 64),
    -- The folder name the package came in; the skill's name once validated.
    name           TEXT NOT NULL,
    trust          TEXT NOT NULL CHECK (trust IN ('FIRST_PARTY', 'IMPORTED')),
    status         TEXT NOT NULL
                   CHECK (status IN ('IMPORTED', 'VALIDATED', 'ENABLED', 'DEPRECATED', 'REVOKED')),
    -- From the manifest, once validated.
    skill_id       TEXT,
    version        TEXT,
    -- The problems the last validation found (a JSON list of text), if any.
    problems_json  TEXT,
    imported_at    INTEGER NOT NULL,
    changed_at     INTEGER NOT NULL,
    CHECK ((status = 'IMPORTED') OR (skill_id IS NOT NULL AND version IS NOT NULL))
) STRICT;

CREATE UNIQUE INDEX skills_one_enabled ON skills (skill_id) WHERE status = 'ENABLED';

CREATE TABLE skill_files (
    digest   TEXT NOT NULL REFERENCES skills (digest),
    path     TEXT NOT NULL,
    content  BLOB NOT NULL,
    PRIMARY KEY (digest, path)
) STRICT;
