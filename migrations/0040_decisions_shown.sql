-- What the person's decisions were shown, and the column maps a table keeps (M9 T9.8;
-- ADR-035, 10; ADR-036, 8).
--
-- Until now a relation the person confirmed or corrected, and a memory item they kept or
-- corrected, counted as seen every newer version of its documents added before the decision, by
-- time. A sync may add one while the confirmation is open, and a removal hides one from it (T9.5's
-- independent review, findings 2 and 11). From this migration a decision records the newer
-- versions its confirmation showed, as a look does: for a relation in `entity_relation_looks`, for
-- a memory item in `memory_versions_seen`. A version no decision or look recorded counts,
-- compared by version, never by time.
--
-- The decisions recorded before this migration were made under the time rule. For each, the
-- newest version of each of its documents added by the time of the decision is recorded as seen,
-- by whoever decided and when, so nothing a person already decided starts to need a look.

CREATE TABLE memory_versions_seen (
    memory_id     TEXT NOT NULL,                        -- the item, across its versions
    workspace_id  TEXT NOT NULL REFERENCES workspaces (id),
    origin        TEXT NOT NULL,                        -- the document, across its versions
    source_id     TEXT NOT NULL REFERENCES sources (id),  -- its newest version the person saw
    seen_by       TEXT NOT NULL,
    seen_at       INTEGER NOT NULL,
    PRIMARY KEY (memory_id, source_id)
) STRICT;

CREATE INDEX memory_versions_seen_by_document ON memory_versions_seen (memory_id, origin);

-- A relation's current version the person decided (CONFIRMED): for each document it rests on,
-- the newest version added by the decision, when newer than the version it rests on.
INSERT OR IGNORE INTO entity_relation_looks
    (relation_id, workspace_id, origin, source_id, looked_by, looked_at)
SELECT r.relation_id, r.workspace_id, used.origin,
       (SELECT later.id FROM sources later
        WHERE later.workspace_id = used.workspace_id AND later.origin = used.origin
          AND later.version > used.version
          AND later.fetched_at <= COALESCE(r.decided_at, r.created_at)
        ORDER BY later.version DESC LIMIT 1),
       COALESCE(r.decided_by, 'Delego'), COALESCE(r.decided_at, r.created_at)
FROM entity_relations r
JOIN entity_relation_sources rs ON rs.relation_version = r.id
JOIN sources used ON used.id = rs.source_id
WHERE r.status = 'CURRENT' AND r.tier = 'CONFIRMED'
  AND EXISTS (
    SELECT 1 FROM sources later
    WHERE later.workspace_id = used.workspace_id AND later.origin = used.origin
      AND later.version > used.version
      AND later.fetched_at <= COALESCE(r.decided_at, r.created_at));

-- A memory item's current version the person kept: the same, for each document it cites.
INSERT OR IGNORE INTO memory_versions_seen
    (memory_id, workspace_id, origin, source_id, seen_by, seen_at)
SELECT m.memory_id, m.workspace_id, used.origin,
       (SELECT later.id FROM sources later
        WHERE later.workspace_id = used.workspace_id AND later.origin = used.origin
          AND later.version > used.version AND later.fetched_at <= m.decided_at
        ORDER BY later.version DESC LIMIT 1),
       COALESCE(m.decided_by, 'Delego'), m.decided_at
FROM memory_items m
JOIN json_each(m.sources_json) cited
JOIN sources used ON used.id = json_extract(cited.value, '$.source_id')
WHERE m.status = 'KEPT' AND m.decided_at IS NOT NULL
  AND EXISTS (
    SELECT 1 FROM sources later
    WHERE later.workspace_id = used.workspace_id AND later.origin = used.origin
      AND later.version > used.version AND later.fetched_at <= m.decided_at);

-- The column maps a table keeps (Silviu, 21 Dec 2026): the maps of the document's last import
-- the person confirmed, and the version it read. When the document has a newer version, Core
-- makes that import's preview by code, and it waits for the person's native confirmation.
CREATE TABLE import_maps (
    workspace_id  TEXT NOT NULL REFERENCES workspaces (id),
    origin        TEXT NOT NULL,                        -- the document, across its versions
    maps_json     TEXT NOT NULL,                        -- [{"from", "to", "relation"}]
    source_id     TEXT NOT NULL REFERENCES sources (id),  -- the version that import read
    saved_by      TEXT NOT NULL,
    saved_at      INTEGER NOT NULL,
    PRIMARY KEY (workspace_id, origin)
) STRICT;
