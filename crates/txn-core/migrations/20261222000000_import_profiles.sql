-- Import profiles: a bank's import settings saved under a name, so a
-- monthly import is one step. Names are unique per user ignoring case.
-- `options` is the CsvOptions JSON (header, rows to skip) and `columns` the
-- ColumnMap JSON (file column of each field); both are read leniently.

CREATE TABLE import_profiles (
    id              BIGSERIAL PRIMARY KEY,
    user_id         BIGINT NOT NULL REFERENCES users ON DELETE CASCADE,
    name            TEXT   NOT NULL CHECK (btrim(name) <> ''),
    options         JSONB  NOT NULL DEFAULT '{}',
    columns         JSONB  NOT NULL DEFAULT '{}',
    default_account TEXT   NOT NULL DEFAULT ''
);

CREATE UNIQUE INDEX import_profiles_user_name ON import_profiles (user_id, lower(name));
