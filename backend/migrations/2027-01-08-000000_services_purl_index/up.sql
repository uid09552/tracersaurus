-- Finding the service that builds a package (the dependency list and graph)
-- looks services up by purl (#263). Approved by the user on 2026-12-26.
-- Expand only. `purl` is stored without a version, so equality is enough.
CREATE INDEX services_purl_idx ON services (tenant_id, purl) WHERE purl IS NOT NULL;
