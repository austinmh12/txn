-- Two-factor sign-in: an authenticator app key per user (TOTP), one-time
-- recovery codes, remembered devices and pending sign-in challenges.
-- Secrets: `totp_secret`/`totp_pending` are AES-256-GCM (nonce || ciphertext)
-- under the server's TXN_SECRET_KEY; codes and tokens are stored only as
-- SHA-256 hashes.

ALTER TABLE users
    ADD COLUMN totp_secret    BYTEA,
    ADD COLUMN totp_pending   BYTEA,
    -- The newest time step a code was accepted for: never accepted twice.
    ADD COLUMN totp_last_step BIGINT;

CREATE TABLE recovery_codes (
    id        BIGSERIAL   PRIMARY KEY,
    user_id   BIGINT      NOT NULL REFERENCES users ON DELETE CASCADE,
    code_hash BYTEA       NOT NULL,
    used_at   TIMESTAMPTZ,
    UNIQUE (user_id, code_hash)
);

CREATE TABLE remembered_devices (
    id           BIGSERIAL   PRIMARY KEY,
    user_id      BIGINT      NOT NULL REFERENCES users ON DELETE CASCADE,
    token_hash   BYTEA       NOT NULL UNIQUE,
    label        TEXT        NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_used_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at   TIMESTAMPTZ NOT NULL
);
CREATE INDEX remembered_devices_user_idx ON remembered_devices (user_id);

CREATE TABLE two_factor_challenges (
    token_hash BYTEA       PRIMARY KEY,
    user_id    BIGINT      NOT NULL REFERENCES users ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL,
    attempts   INTEGER     NOT NULL DEFAULT 0
);
CREATE INDEX two_factor_challenges_user_idx ON two_factor_challenges (user_id);

-- The remembered device a session signed in with (or remembered), so the
-- Settings list can mark "this device". Forgetting the device keeps the session.
ALTER TABLE sessions
    ADD COLUMN device_id BIGINT REFERENCES remembered_devices ON DELETE SET NULL;
