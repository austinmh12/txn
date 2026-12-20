-- Category groups: a named set of categories (Food -> Groceries, Restaurants).
-- Names are unique per user ignoring case. A category sits in at most one
-- group; membership has its own table so the protected built-ins ("Other",
-- "Start") can join a group without being updated. Deleting a group leaves its
-- categories ungrouped; deleting a category (or the user) drops its membership.

CREATE TABLE category_groups (
    id      BIGSERIAL PRIMARY KEY,
    user_id BIGINT NOT NULL REFERENCES users ON DELETE CASCADE,
    name    TEXT   NOT NULL CHECK (btrim(name) <> ''),
    UNIQUE (user_id, id)
);

CREATE UNIQUE INDEX category_groups_user_name ON category_groups (user_id, lower(name));

CREATE TABLE category_group_members (
    user_id     BIGINT NOT NULL REFERENCES users ON DELETE CASCADE,
    category_id BIGINT NOT NULL,
    group_id    BIGINT NOT NULL,
    PRIMARY KEY (user_id, category_id),
    FOREIGN KEY (user_id, category_id) REFERENCES categories (user_id, id) ON DELETE CASCADE,
    FOREIGN KEY (user_id, group_id) REFERENCES category_groups (user_id, id) ON DELETE CASCADE
);

-- Monthly budgets per group, like `budgets` per category: an amount from a
-- month on, 0 = no budget from then on. Deleting the group deletes them.
CREATE TABLE group_budgets (
    id           BIGSERIAL PRIMARY KEY,
    user_id      BIGINT NOT NULL REFERENCES users ON DELETE CASCADE,
    group_id     BIGINT NOT NULL,
    start_month  DATE   NOT NULL CHECK (EXTRACT(DAY FROM start_month) = 1),
    amount_cents BIGINT NOT NULL CHECK (amount_cents >= 0),
    FOREIGN KEY (user_id, group_id) REFERENCES category_groups (user_id, id) ON DELETE CASCADE,
    UNIQUE (user_id, group_id, start_month)
);
