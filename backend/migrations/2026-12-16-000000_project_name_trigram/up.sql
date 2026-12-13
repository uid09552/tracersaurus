-- T2.2: substring search on project names (REQ-PROJ-006). `ILIKE '%x%'` uses
-- this index; the tenant filter comes from row-level security and from
-- `projects_tenant_id_name_key`. Additive only (expand step).
CREATE INDEX projects_name_trgm ON projects USING gin (name gin_trgm_ops);
