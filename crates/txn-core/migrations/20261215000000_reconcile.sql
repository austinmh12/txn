-- Reconciling against bank statements. Each side of a transaction has its
-- own cleared mark: a Checking -> Card payment can be cleared on the
-- Checking statement and later on the card's.

ALTER TABLE transactions
    ADD COLUMN from_cleared BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN to_cleared   BOOLEAN NOT NULL DEFAULT FALSE;

-- One row per finished reconciliation of an account.
CREATE TABLE reconciliations (
    id             BIGSERIAL   PRIMARY KEY,
    user_id        BIGINT      NOT NULL REFERENCES users ON DELETE CASCADE,
    account_id     BIGINT      NOT NULL,
    statement_date DATE        NOT NULL,
    -- Signed, as the app shows the balance (a card you owe on is negative).
    balance_cents  BIGINT      NOT NULL,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (user_id, account_id) REFERENCES accounts (user_id, id) ON DELETE CASCADE
);
CREATE INDEX reconciliations_account_idx ON reconciliations (user_id, account_id, statement_date);
