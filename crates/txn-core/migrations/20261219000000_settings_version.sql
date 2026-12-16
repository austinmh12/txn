-- Change-detecting sync: apps poll the user's change counters (GET /api/version)
-- and reload only what changed. `users.settings_version` counts every save of the
-- user's settings (and a restore, which replaces them), next to `data_version`.

ALTER TABLE users ADD COLUMN settings_version BIGINT NOT NULL DEFAULT 0;
