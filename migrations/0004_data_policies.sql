-- Workspace data policies (M2 T2.10; security.md §9): for each data class, the provider
-- localities its data may go to. A workspace without a row has the defaults of §9 (public and
-- internal anywhere, confidential local only, secret never). Written by Core; every change is an
-- event on the workspace stream. Secret data is never allowed anywhere, whatever is stored:
-- `delego-policy` refuses such a policy and decides every model call.

CREATE TABLE data_policies (
    workspace_id  TEXT PRIMARY KEY REFERENCES workspaces (id),
    -- {"PUBLIC": ["LOCAL", "LAN", "REMOTE"], ...}, as `DataPolicy::to_names` writes it.
    policy_json   TEXT NOT NULL,
    updated_at    INTEGER NOT NULL
) STRICT;
