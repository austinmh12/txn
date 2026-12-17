-- Signed-in devices: what each session signed in from, for the Settings list
-- ("Firefox on Windows", from the sign-in's User-Agent). Sessions from before
-- this migration have none and show as "Unknown device".
ALTER TABLE sessions
    ADD COLUMN label TEXT;
