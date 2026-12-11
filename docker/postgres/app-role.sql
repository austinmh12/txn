-- Creates the limited role the server connects as. Run once, by
-- init/01-app-role.sh, as the database owner ($POSTGRES_USER) on a fresh
-- data directory. psql variables:
--   app_role      the role to create (txn_app)
--   app_password  its password ($TXN_APP_PASSWORD)
--   owner         the owner role that runs `txn-admin migrate` ($POSTGRES_USER)
--   dbname        the app database ($POSTGRES_DB, i.e. transactions)
--
-- The role can read and write rows but has no DDL rights: tables are created
-- later by `txn-admin migrate` as the owner, and the default privileges below
-- grant txn_app access to them as they appear. txn-admin's tests/grants.rs
-- runs this file against a throwaway database to prove it.

CREATE ROLE :"app_role" LOGIN PASSWORD :'app_password';

GRANT CONNECT ON DATABASE :"dbname" TO :"app_role";
GRANT USAGE ON SCHEMA public TO :"app_role";
-- PUBLIC has no CREATE on schema public since Postgres 15; make sure anyway.
REVOKE CREATE ON SCHEMA public FROM PUBLIC;

ALTER DEFAULT PRIVILEGES FOR ROLE :"owner" IN SCHEMA public
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO :"app_role";
ALTER DEFAULT PRIVILEGES FOR ROLE :"owner" IN SCHEMA public
    GRANT USAGE, SELECT ON SEQUENCES TO :"app_role";
