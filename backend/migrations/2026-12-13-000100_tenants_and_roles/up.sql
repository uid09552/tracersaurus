-- Tenant isolation (task T1.4, ADR 0002).
--
-- Two kinds of database role:
--   * the owner runs the migrations and owns every table;
--   * the application connects as a member of `tracersaurus_app`, which owns
--     nothing, cannot change the schema and has no BYPASSRLS.
-- Creating the group role needs CREATEROLE (managed Postgres admin users have
-- it). The operator then makes the service's login role a member:
--   CREATE ROLE tracersaurus LOGIN PASSWORD '...' IN ROLE tracersaurus_app;

DO $$
BEGIN
  IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'tracersaurus_app') THEN
    CREATE ROLE tracersaurus_app NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS;
  END IF;
EXCEPTION
  -- Another database of the same server created it a moment ago.
  WHEN duplicate_object OR unique_violation THEN NULL;
END
$$;

-- Older Postgres versions let everybody create objects in `public`.
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO tracersaurus_app;
-- /readyz reads the migration bookkeeping.
GRANT SELECT ON __diesel_schema_migrations TO tracersaurus_app;

-- The tenant of the current transaction, set by the one wrapper that opens
-- tenant transactions (`set_config('app.tenant_id', $1, true)`). Unset or
-- empty means no tenant: NULL, so every policy matches no row (never an error).
CREATE FUNCTION current_tenant_id() RETURNS uuid
  LANGUAGE sql STABLE
  AS $$ SELECT NULLIF(current_setting('app.tenant_id', true), '')::uuid $$;

-- The only table without a tenant_id: it is the list of tenants. The
-- application can read and register tenants, never change or delete them.
CREATE TABLE tenants (
  id           uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
  name         text        NOT NULL UNIQUE
                           CONSTRAINT tenants_name_shape CHECK (name ~ '^[a-z][a-z0-9-]{1,61}[a-z0-9]$'),
  display_name text        CONSTRAINT tenants_display_name_length CHECK (char_length(display_name) <= 200),
  created_at   timestamptz NOT NULL DEFAULT now()
);
REVOKE ALL ON tenants FROM PUBLIC;
GRANT SELECT, INSERT ON tenants TO tracersaurus_app;

-- Every later tenant table calls this once, in its own migration, right after
-- CREATE TABLE: `SELECT enable_tenant_rls('projects');`. The table must have
-- `tenant_id uuid NOT NULL`. The schema lint fails the build otherwise.
CREATE FUNCTION enable_tenant_rls(target regclass) RETURNS void
  LANGUAGE plpgsql
  AS $$
BEGIN
  EXECUTE format('ALTER TABLE %s ENABLE ROW LEVEL SECURITY', target);
  EXECUTE format('ALTER TABLE %s FORCE ROW LEVEL SECURITY', target);
  EXECUTE format(
    'CREATE POLICY tenant_isolation ON %s USING (tenant_id = current_tenant_id()) WITH CHECK (tenant_id = current_tenant_id())',
    target);
  EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON %s TO tracersaurus_app', target);
END
$$;
REVOKE ALL ON FUNCTION enable_tenant_rls(regclass) FROM PUBLIC;

-- Tables and sequences created later by the owner are usable by the
-- application. `tenants` above is already created, so it keeps its narrower grant.
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO tracersaurus_app;
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT USAGE, SELECT ON SEQUENCES TO tracersaurus_app;
