-- Model providers and model profiles (M2 T2.8; architecture.md §9, model-gateway.md §4, §5).
--
-- Providers are user configuration, written by Core. A provider's endpoint is fixed once added:
-- to point Delego elsewhere the user adds another provider, so a run pinned to a provider id
-- always means the same endpoint. Only `enabled` changes. Every change is an event on the
-- workspace stream (where data may go is part of the audit trail). No secret is stored here:
-- `credential_ref` names an entry in the OS credential store.

CREATE TABLE providers (
    id              TEXT PRIMARY KEY,           -- chosen by the user, stable
    workspace_id    TEXT NOT NULL REFERENCES workspaces (id),
    protocol        TEXT NOT NULL,              -- a protocol family id (`delego_models::adapters`)
    base_url        TEXT NOT NULL,
    auth            TEXT NOT NULL CHECK (auth IN ('none', 'bearer', 'x-api-key')),
    credential_ref  TEXT,
    -- Declared by the user; it may only make the computed locality stricter (§4).
    locality        TEXT CHECK (locality IN ('LOCAL', 'LAN', 'REMOTE')),
    enabled         INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    -- A key is sent exactly when the provider authenticates.
    CHECK ((auth = 'none') = (credential_ref IS NULL)),
    CHECK (length(id) BETWEEN 1 AND 64)
) STRICT;

CREATE TABLE model_profiles (
    id                         TEXT PRIMARY KEY,
    provider_id                TEXT NOT NULL REFERENCES providers (id),
    model_id                   TEXT NOT NULL,   -- from the user or a listing, never guessed
    adapter_version            TEXT NOT NULL,
    -- Pinned by runs; qualification (T2.9) raises it when the capabilities change.
    version                    INTEGER NOT NULL CHECK (version >= 1),
    capabilities_json          TEXT NOT NULL,
    enabled                    INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    qualified_at               INTEGER,
    qualification_report_ref   TEXT,
    created_at                 INTEGER NOT NULL,
    updated_at                 INTEGER NOT NULL,
    UNIQUE (provider_id, model_id),
    CHECK (length(model_id) BETWEEN 1 AND 256)
) STRICT;
