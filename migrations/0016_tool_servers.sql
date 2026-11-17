-- Tool servers and the review of their tools (M5 T5.11; security.md §10, ADR-014).
--
-- A tool server is a connection the person adds: a Delego-assigned id, the person's name for
-- it, its endpoint and locality, and what the server says about itself (a label, never its
-- identity). Written by Core; every change is an event on the workspace stream.
--
-- Each tool the server lists is a row: the server's own text, schema and annotations as they
-- were last listed, their digest, and whether the server still lists it. The person's review
-- is a decision (UNREVIEWED, APPROVED, REFUSED). An approval fixes the digest it was given for,
-- the class and egress the person chose, the closed schema Delego validates and the
-- description the model is told. A tool is usable only while it is listed with that digest and
-- its server is active: its status (CHANGED, GONE) is derived when it is read, never stored.

CREATE TABLE tool_servers (
    id                TEXT PRIMARY KEY,            -- a ConnectionId (UUIDv7), chosen by Core
    workspace_id      TEXT NOT NULL REFERENCES workspaces (id),
    name              TEXT NOT NULL,               -- chosen by the person; part of tool ids
    url               TEXT NOT NULL,
    locality          TEXT NOT NULL CHECK (locality IN ('LOCAL', 'LAN', 'REMOTE')),
    label             TEXT NOT NULL,               -- the server's self-reported name
    protocol_version  TEXT NOT NULL,
    created_at        INTEGER NOT NULL,
    checked_at        INTEGER,
    removed_at        INTEGER,
    CHECK (length(name) BETWEEN 1 AND 16)
) STRICT;

-- One active server per name, so one tool id per tool.
CREATE UNIQUE INDEX tool_servers_active_name ON tool_servers (name) WHERE removed_at IS NULL;

CREATE TABLE server_tools (
    server_id             TEXT NOT NULL REFERENCES tool_servers (id),
    name                  TEXT NOT NULL,           -- the server's name for the tool
    description           TEXT NOT NULL,           -- the server's text, as last listed
    input_schema_json     TEXT NOT NULL,
    annotations_json      TEXT NOT NULL,           -- hints, kept as data only
    digest                TEXT NOT NULL,           -- of the name, description and schema listed
    listed                INTEGER NOT NULL CHECK (listed IN (0, 1)),
    listed_at             INTEGER NOT NULL,
    decision              TEXT NOT NULL CHECK (decision IN ('UNREVIEWED', 'APPROVED', 'REFUSED')),
    approved_digest       TEXT,
    class                 TEXT CHECK (class IN ('R1', 'R2', 'R3')),
    egress                INTEGER CHECK (egress IN (0, 1)),
    approved_schema_json  TEXT,
    approved_description  TEXT,
    reviewed_at           INTEGER,
    PRIMARY KEY (server_id, name),
    -- An approval carries everything it fixes; any other decision carries none of it.
    CHECK (
        (decision = 'APPROVED' AND approved_digest IS NOT NULL AND class IS NOT NULL
            AND egress IS NOT NULL AND approved_schema_json IS NOT NULL
            AND approved_description IS NOT NULL)
        OR (decision <> 'APPROVED' AND approved_digest IS NULL AND class IS NULL
            AND egress IS NULL AND approved_schema_json IS NULL AND approved_description IS NULL)
    )
) STRICT;
