-- The built-in category for starting balances. Its transactions count toward
-- balances but are left off the Details page.
--
-- An existing user category called "start" (any case) becomes the built-in
-- one, keeping its transactions; it is renamed to the canonical "Start".
UPDATE categories SET name = 'Start', is_protected = TRUE WHERE lower(name) = 'start';
INSERT INTO categories (name, is_protected)
SELECT 'Start', TRUE
WHERE NOT EXISTS (SELECT 1 FROM categories WHERE lower(name) = 'start');
