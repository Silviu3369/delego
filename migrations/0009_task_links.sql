-- Links between tasks (M3 T3.6b; ux.md §4.3, §4.3a). A task that follows up a run of another
-- task: a question about its work, or a new instruction in the same conversation. The link is
-- written with the task, in the transaction that creates its run, and never changes; the run it
-- follows must exist in the same workspace. A hand-over (an exact output passed to another
-- agent's task, M4) will be a link of its own.
CREATE TABLE task_links (
    task_id         TEXT PRIMARY KEY REFERENCES tasks (id),
    follows_run_id  TEXT NOT NULL REFERENCES runs (id),
    created_at      INTEGER NOT NULL
) STRICT;

CREATE INDEX task_links_by_followed_run ON task_links (follows_run_id, created_at);
