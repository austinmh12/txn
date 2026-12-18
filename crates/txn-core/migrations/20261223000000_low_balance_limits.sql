-- Low-balance limits: Lookahead and Summary warn on the first day a tracked
-- account's projected balance would drop below its limit. One per account,
-- any amount (a card's limit can be negative). Deleting the account (or the
-- user) deletes its limit.

CREATE TABLE low_balance_limits (
    user_id     BIGINT NOT NULL REFERENCES users ON DELETE CASCADE,
    account_id  BIGINT NOT NULL,
    limit_cents BIGINT NOT NULL,
    PRIMARY KEY (user_id, account_id),
    FOREIGN KEY (user_id, account_id) REFERENCES accounts (user_id, id) ON DELETE CASCADE
);
