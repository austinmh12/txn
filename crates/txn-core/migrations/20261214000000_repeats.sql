-- Repeating entries kept as a rule. Real transaction rows are generated from
-- each repeat up to a rolling horizon (12 months after today) and topped up
-- as time passes; `generated_through` says how far that has gone.

CREATE TABLE repeats (
    id                BIGSERIAL PRIMARY KEY,
    user_id           BIGINT  NOT NULL REFERENCES users ON DELETE CASCADE,
    memo              TEXT    NOT NULL DEFAULT '',
    amount_cents      BIGINT  NOT NULL CHECK (amount_cents > 0),
    category_id       BIGINT  NOT NULL,
    from_account_id   BIGINT  NOT NULL,
    to_account_id     BIGINT  NOT NULL,
    -- Anchor: the first occurrence.
    start_date        DATE    NOT NULL,
    every             INTEGER NOT NULL CHECK (every > 0),
    unit              TEXT    NOT NULL CHECK (unit IN ('day', 'week', 'month', 'year')),
    -- NULL means no end.
    until             DATE,
    -- Occurrences up to here already exist (or existed and were deleted).
    generated_through DATE    NOT NULL,
    FOREIGN KEY (user_id, category_id) REFERENCES categories (user_id, id),
    FOREIGN KEY (user_id, from_account_id) REFERENCES accounts (user_id, id),
    FOREIGN KEY (user_id, to_account_id) REFERENCES accounts (user_id, id),
    CHECK (from_account_id <> to_account_id),
    CHECK (until IS NULL OR until >= start_date),
    UNIQUE (user_id, id)
);
CREATE INDEX repeats_user_idx ON repeats (user_id);

-- Occurrences point at their repeat. Deleting the repeat keeps past and
-- edited occurrences as ordinary transactions.
ALTER TABLE transactions
    ADD COLUMN repeat_id     BIGINT,
    ADD COLUMN repeat_edited BOOLEAN NOT NULL DEFAULT FALSE,
    ADD FOREIGN KEY (user_id, repeat_id) REFERENCES repeats (user_id, id)
        ON DELETE SET NULL (repeat_id);
CREATE INDEX transactions_repeat_idx ON transactions (repeat_id);
