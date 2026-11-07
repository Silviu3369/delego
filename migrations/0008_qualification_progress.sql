-- Qualification progress (M2, 7 Nov 2026): a full qualification that a provider stops (a daily
-- quota smaller than the plan) is kept run by run and continued by the next
-- `ctl model qualify`. It becomes the model's profile only when the plan is complete, in the
-- same transaction that deletes it. Core discards it when the adapter version changed, when it
-- is older than seven days, or when the model answers under another identity.
CREATE TABLE qualification_progress (
    provider_id      TEXT NOT NULL,
    model_id         TEXT NOT NULL,
    adapter_version  TEXT NOT NULL,
    progress_json    TEXT NOT NULL,
    started_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL,
    PRIMARY KEY (provider_id, model_id),
    FOREIGN KEY (provider_id, model_id) REFERENCES model_profiles (provider_id, model_id)
) STRICT;
