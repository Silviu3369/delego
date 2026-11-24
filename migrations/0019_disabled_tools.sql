-- Tools the person disabled in the catalogue (M5 T5.13; ux.md §5.4): no call of such a tool
-- runs, in any task, whatever grant or approval exists (the policy's rule 2b). A row is a tool
-- disabled now; enabling it again removes the row. Written by Core only; every change is an
-- event on the workspace stream (`tool.disabled`, `tool.enabled`).

CREATE TABLE disabled_tools (
    workspace_id  TEXT NOT NULL REFERENCES workspaces (id),
    tool_id       TEXT NOT NULL CHECK (length(tool_id) BETWEEN 1 AND 256),
    disabled_by   TEXT NOT NULL,
    disabled_at   INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, tool_id)
) STRICT;
