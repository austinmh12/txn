-- Baseline schema: app users, their sessions and settings, and each user's
-- own categories, accounts, bills and transactions.

CREATE TABLE users (
    id            BIGSERIAL   PRIMARY KEY,
    username      TEXT        NOT NULL CHECK (btrim(username) <> ''),
    -- Argon2id PHC string.
    password_hash TEXT        NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX users_username_key ON users (lower(username));

CREATE TABLE sessions (
    -- SHA-256 of the session token; the token itself is never stored.
    token_hash   BYTEA       PRIMARY KEY,
    user_id      BIGINT      NOT NULL REFERENCES users ON DELETE CASCADE,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_used_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX sessions_user_idx ON sessions (user_id);

-- A serialized `UserSettings`. A missing row means the defaults.
CREATE TABLE user_settings (
    user_id  BIGINT PRIMARY KEY REFERENCES users ON DELETE CASCADE,
    settings JSONB  NOT NULL
);

CREATE TABLE categories (
    id           BIGSERIAL PRIMARY KEY,
    user_id      BIGINT    NOT NULL REFERENCES users ON DELETE CASCADE,
    name         TEXT      NOT NULL CHECK (btrim(name) <> ''),
    is_protected BOOLEAN   NOT NULL DEFAULT FALSE,
    -- Target of the composite foreign keys that keep rows within one user.
    UNIQUE (user_id, id)
);
CREATE UNIQUE INDEX categories_name_key ON categories (user_id, lower(name));

-- Guards each user's built-in "Other" and "Start" even against direct SQL.
-- Deleting the user still removes them: by the time the cascade reaches the
-- category, the owning user row is gone.
CREATE FUNCTION protect_category() RETURNS trigger AS $$
BEGIN
    IF OLD.is_protected THEN
        IF TG_OP = 'DELETE' AND NOT EXISTS (SELECT 1 FROM users WHERE id = OLD.user_id) THEN
            RETURN OLD;
        END IF;
        RAISE EXCEPTION 'category "%" is protected', OLD.name USING ERRCODE = 'P0001';
    END IF;
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    RETURN NEW;
END
$$ LANGUAGE plpgsql;

CREATE TRIGGER categories_protect
    BEFORE UPDATE OR DELETE ON categories
    FOR EACH ROW EXECUTE FUNCTION protect_category();

-- Every new user gets their own built-in categories: "Other" (where deleted
-- categories' rows move) and "Start" (starting balances, left off the
-- Details page).
CREATE FUNCTION create_builtin_categories() RETURNS trigger AS $$
BEGIN
    INSERT INTO categories (user_id, name, is_protected)
    VALUES (NEW.id, 'Other', TRUE), (NEW.id, 'Start', TRUE);
    RETURN NULL;
END
$$ LANGUAGE plpgsql;

CREATE TRIGGER users_builtin_categories
    AFTER INSERT ON users
    FOR EACH ROW EXECUTE FUNCTION create_builtin_categories();

CREATE TABLE accounts (
    id      BIGSERIAL PRIMARY KEY,
    user_id BIGINT    NOT NULL REFERENCES users ON DELETE CASCADE,
    name    TEXT      NOT NULL CHECK (btrim(name) <> ''),
    tracked BOOLEAN   NOT NULL DEFAULT TRUE,
    UNIQUE (user_id, id)
);
CREATE UNIQUE INDEX accounts_name_key ON accounts (user_id, lower(name));

CREATE TABLE bills (
    id              BIGSERIAL PRIMARY KEY,
    user_id         BIGINT    NOT NULL REFERENCES users ON DELETE CASCADE,
    memo            TEXT      NOT NULL CHECK (btrim(memo) <> ''),
    amount_cents    BIGINT    NOT NULL CHECK (amount_cents > 0),
    category_id     BIGINT    NOT NULL,
    from_account_id BIGINT,
    to_account_id   BIGINT,
    FOREIGN KEY (user_id, category_id) REFERENCES categories (user_id, id),
    FOREIGN KEY (user_id, from_account_id) REFERENCES accounts (user_id, id),
    FOREIGN KEY (user_id, to_account_id) REFERENCES accounts (user_id, id),
    CHECK (from_account_id IS DISTINCT FROM to_account_id OR from_account_id IS NULL)
);
CREATE UNIQUE INDEX bills_memo_key ON bills (user_id, lower(memo));

CREATE TABLE transactions (
    id              BIGSERIAL PRIMARY KEY,
    user_id         BIGINT    NOT NULL REFERENCES users ON DELETE CASCADE,
    date            DATE      NOT NULL,
    memo            TEXT      NOT NULL DEFAULT '',
    amount_cents    BIGINT    NOT NULL CHECK (amount_cents > 0),
    category_id     BIGINT    NOT NULL,
    from_account_id BIGINT    NOT NULL,
    to_account_id   BIGINT    NOT NULL,
    FOREIGN KEY (user_id, category_id) REFERENCES categories (user_id, id),
    FOREIGN KEY (user_id, from_account_id) REFERENCES accounts (user_id, id),
    FOREIGN KEY (user_id, to_account_id) REFERENCES accounts (user_id, id),
    CHECK (from_account_id <> to_account_id)
);
CREATE INDEX transactions_user_date_idx ON transactions (user_id, date);
CREATE INDEX transactions_category_idx ON transactions (category_id);
