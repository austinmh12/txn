CREATE TABLE categories (
    id           BIGSERIAL PRIMARY KEY,
    name         TEXT    NOT NULL CHECK (btrim(name) <> ''),
    is_protected BOOLEAN NOT NULL DEFAULT FALSE
);
CREATE UNIQUE INDEX categories_name_key ON categories (lower(name));

-- The built-in fallback category. Deleted categories' rows move here.
INSERT INTO categories (name, is_protected) VALUES ('Other', TRUE);

-- Guards the fallback category even against direct SQL.
CREATE FUNCTION protect_category() RETURNS trigger AS $$
BEGIN
    IF OLD.is_protected THEN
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

CREATE TABLE accounts (
    id      BIGSERIAL PRIMARY KEY,
    name    TEXT    NOT NULL CHECK (btrim(name) <> ''),
    tracked BOOLEAN NOT NULL DEFAULT TRUE
);
CREATE UNIQUE INDEX accounts_name_key ON accounts (lower(name));

CREATE TABLE bills (
    id              BIGSERIAL PRIMARY KEY,
    memo            TEXT   NOT NULL CHECK (btrim(memo) <> ''),
    amount_cents    BIGINT NOT NULL CHECK (amount_cents > 0),
    category_id     BIGINT NOT NULL REFERENCES categories (id),
    from_account_id BIGINT REFERENCES accounts (id),
    to_account_id   BIGINT REFERENCES accounts (id),
    CHECK (from_account_id IS DISTINCT FROM to_account_id OR from_account_id IS NULL)
);
CREATE UNIQUE INDEX bills_memo_key ON bills (lower(memo));

CREATE TABLE transactions (
    id              BIGSERIAL PRIMARY KEY,
    date            DATE   NOT NULL,
    memo            TEXT   NOT NULL DEFAULT '',
    amount_cents    BIGINT NOT NULL CHECK (amount_cents > 0),
    category_id     BIGINT NOT NULL REFERENCES categories (id),
    from_account_id BIGINT NOT NULL REFERENCES accounts (id),
    to_account_id   BIGINT NOT NULL REFERENCES accounts (id),
    CHECK (from_account_id <> to_account_id)
);
CREATE INDEX transactions_date_idx ON transactions (date);
CREATE INDEX transactions_category_idx ON transactions (category_id);
