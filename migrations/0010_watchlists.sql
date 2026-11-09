-- The watchlist of a workspace (M3 T3.6b; ux.md §3): the objects a person pinned to keep in
-- view, in their order. A display preference: it grants nothing and decides nothing, so it is
-- not an event on the workspace's chain; it is replaced as a whole. Written by Core, which
-- checks each item (a known kind, a plain id, at most 50 items, none twice).
CREATE TABLE watchlists (
    workspace_id  TEXT PRIMARY KEY REFERENCES workspaces (id),
    -- [{"kind": "run", "id": "..."}, ...]
    items_json    TEXT NOT NULL,
    updated_at    INTEGER NOT NULL
) STRICT;
