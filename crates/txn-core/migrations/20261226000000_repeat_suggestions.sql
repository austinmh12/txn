-- Dismissed repeat suggestions: a description (trimmed, lower case) and
-- amount the user said is not a repeat, so it is not suggested again.
-- Deleting all data (or the user) deletes them.

CREATE TABLE repeat_suggestion_dismissals (
    user_id      BIGINT NOT NULL REFERENCES users ON DELETE CASCADE,
    memo_key     TEXT   NOT NULL,
    amount_cents BIGINT NOT NULL,
    PRIMARY KEY (user_id, memo_key, amount_cents)
);
