-- Accounts (M4 T4.2; architecture.md §9, security.md §8.1): what a connector acts on, added by
-- the person. An account names its connector, the one destination it may write to (for the
-- first connector, one repository), and the name of its token in Windows Credential Manager,
-- which is always `delego/account/<name>`: no column holds a token, and configuration can
-- never point Delego at another application's credentials. Written by Core; every change is
-- an event on the workspace stream.
--
-- Removing an account keeps its row (runs, approvals and grants name it by id) and stops
-- Delego from using it; it revokes nothing at the service.

CREATE TABLE accounts (
    id              TEXT PRIMARY KEY,            -- a ConnectionId (UUIDv7), chosen by Core
    workspace_id    TEXT NOT NULL REFERENCES workspaces (id),
    name            TEXT NOT NULL,               -- chosen by the person
    connector       TEXT NOT NULL,               -- a connector id of `delego_tools::connectors`
    destination     TEXT NOT NULL,               -- checked by that connector when added
    credential_ref  TEXT NOT NULL,
    created_at      INTEGER NOT NULL,
    removed_at      INTEGER,
    CHECK (length(name) BETWEEN 1 AND 64),
    -- The token's name follows from the account's name.
    CHECK (credential_ref = 'delego/account/' || name)
) STRICT;

-- One active account per name, so one token per name.
CREATE UNIQUE INDEX accounts_active_name ON accounts (name) WHERE removed_at IS NULL;
