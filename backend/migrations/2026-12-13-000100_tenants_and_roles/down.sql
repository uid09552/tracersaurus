-- The group role `tracersaurus_app` is cluster-wide and may serve other
-- databases, so it is kept. Tenant tables must be gone before this runs,
-- because their policies use current_tenant_id().
ALTER DEFAULT PRIVILEGES IN SCHEMA public REVOKE USAGE, SELECT ON SEQUENCES FROM tracersaurus_app;
ALTER DEFAULT PRIVILEGES IN SCHEMA public REVOKE SELECT, INSERT, UPDATE, DELETE ON TABLES FROM tracersaurus_app;
DROP FUNCTION IF EXISTS enable_tenant_rls(regclass);
DROP TABLE IF EXISTS tenants;
DROP FUNCTION IF EXISTS current_tenant_id();
REVOKE SELECT ON __diesel_schema_migrations FROM tracersaurus_app;
REVOKE USAGE ON SCHEMA public FROM tracersaurus_app;
