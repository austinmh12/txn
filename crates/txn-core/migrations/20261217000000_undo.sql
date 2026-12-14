-- Undo for bulk changes: a restore point (the user's data before the change,
-- in the backup format) is saved by every undoable bulk change, and
-- `users.data_version` counts every change to a user's data so an undo can
-- say how many later changes it also undoes.

ALTER TABLE users ADD COLUMN data_version BIGINT NOT NULL DEFAULT 0;

CREATE TABLE undo_points (
    id           BIGSERIAL   PRIMARY KEY,
    user_id      BIGINT      NOT NULL REFERENCES users ON DELETE CASCADE,
    kind         TEXT        NOT NULL,
    label        TEXT        NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    data_version BIGINT      NOT NULL,
    backup       JSONB       NOT NULL
);

CREATE INDEX undo_points_user_idx ON undo_points (user_id, id);
