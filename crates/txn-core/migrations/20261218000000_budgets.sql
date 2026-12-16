-- Monthly budgets per category: an amount from a month on. A later entry for
-- the same category replaces the amount from its month on; 0 means "no budget
-- from this month on". Deleting the category (or the user) deletes its budgets.

CREATE TABLE budgets (
    id           BIGSERIAL PRIMARY KEY,
    user_id      BIGINT NOT NULL REFERENCES users ON DELETE CASCADE,
    category_id  BIGINT NOT NULL,
    start_month  DATE   NOT NULL CHECK (EXTRACT(DAY FROM start_month) = 1),
    amount_cents BIGINT NOT NULL CHECK (amount_cents >= 0),
    FOREIGN KEY (user_id, category_id) REFERENCES categories (user_id, id) ON DELETE CASCADE,
    UNIQUE (user_id, category_id, start_month)
);
