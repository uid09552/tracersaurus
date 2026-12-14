-- Dependencies (task T6.2). Tenant-scoped, row-level security.
-- Approved in the session of 2026-12-14 by merging the proposal (#153):
-- docs/designs/t6.2-dependencies.md.
-- One row per direct dependency of a service version: a package or another
-- service version. `manual` rows are made through the API; `sbom` rows are
-- written by the SBOM worker (T7.3) and replaced with the SBOM revision.

CREATE TABLE dependencies (
  id                        uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id                 uuid        NOT NULL REFERENCES tenants (id),
  service_version_id        uuid        NOT NULL,
  target_package_id         uuid,
  target_service_version_id uuid,
  source                    text        NOT NULL CHECK (source IN ('manual', 'sbom')),
  -- Set for source = 'sbom'. The foreign key to the sboms table is added by T7.1.
  sbom_id                   uuid,
  created_at                timestamptz NOT NULL DEFAULT now(),
  created_by_kind           text        NOT NULL CHECK (created_by_kind IN ('user', 'apiKey')),
  created_by_id             text        NOT NULL CHECK (char_length(created_by_id) <= 255),
  created_by_name           text        NOT NULL CHECK (char_length(created_by_name) <= 255),
  FOREIGN KEY (tenant_id, service_version_id)        REFERENCES service_versions (tenant_id, id),
  FOREIGN KEY (tenant_id, target_package_id)         REFERENCES packages (tenant_id, id),
  FOREIGN KEY (tenant_id, target_service_version_id) REFERENCES service_versions (tenant_id, id),
  -- Exactly one target, and a version cannot depend on itself.
  CONSTRAINT dependencies_one_target CHECK ((target_package_id IS NULL) <> (target_service_version_id IS NULL)),
  CONSTRAINT dependencies_not_self CHECK (target_service_version_id IS DISTINCT FROM service_version_id),
  CONSTRAINT dependencies_sbom_ref CHECK ((source = 'sbom') = (sbom_id IS NOT NULL)),
  UNIQUE (tenant_id, id)
);
SELECT enable_tenant_rls('dependencies');
-- Idempotent manual links: the same target twice is one row.
CREATE UNIQUE INDEX dependencies_manual_package_uq ON dependencies (tenant_id, service_version_id, target_package_id)
  WHERE source = 'manual' AND target_package_id IS NOT NULL;
CREATE UNIQUE INDEX dependencies_manual_service_uq ON dependencies (tenant_id, service_version_id, target_service_version_id)
  WHERE source = 'manual' AND target_service_version_id IS NOT NULL;
-- Both directions, `tenant_id` first (ARCHITECTURE.md): forward lists and backward lookups.
CREATE INDEX dependencies_forward_idx ON dependencies (tenant_id, service_version_id, id);
CREATE INDEX dependencies_back_package_idx ON dependencies (tenant_id, target_package_id) WHERE target_package_id IS NOT NULL;
CREATE INDEX dependencies_back_service_idx ON dependencies (tenant_id, target_service_version_id) WHERE target_service_version_id IS NOT NULL;
