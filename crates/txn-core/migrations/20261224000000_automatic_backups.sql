-- Automatic backups: once a day the server saves each user's data (in the
-- backup format, like a Back up file) and keeps the newest 14. `counts` is
-- what the backup holds, so the Settings list doesn't read whole backups.
CREATE TABLE automatic_backups (
    id         BIGSERIAL   PRIMARY KEY,
    user_id    BIGINT      NOT NULL REFERENCES users ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    counts     JSONB       NOT NULL,
    backup     JSONB       NOT NULL
);

CREATE INDEX automatic_backups_user_idx ON automatic_backups (user_id, created_at DESC);
