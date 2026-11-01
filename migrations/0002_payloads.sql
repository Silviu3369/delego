-- Event payloads (M1 T1.7): policy decisions and tool receipts.
--
-- Access-controlled storage with its own retention (architecture.md §15): a payload may be
-- deleted under retention while its event keeps the payload_hash, so the hash chain still
-- verifies. Never written to ordinary logs.

CREATE TABLE payloads (
    -- The id of the event that carries the payload (events.payload_ref).
    id          TEXT PRIMARY KEY REFERENCES events (id),
    sha256      BLOB NOT NULL CHECK (length(sha256) = 32),
    media_type  TEXT NOT NULL,
    body        BLOB NOT NULL,
    created_at  INTEGER NOT NULL
) STRICT;
