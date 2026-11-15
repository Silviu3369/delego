-- A model's context window (M5 T5.5, external audit F5): the tokens one call may hold, as the
-- person configures it from the provider's documentation. NULL: not configured, and the engine
-- applies its conservative default. A run pins the value with the model when it is created.

ALTER TABLE model_profiles ADD COLUMN context_window INTEGER;
