-- Service versions (task T4.1). Tenant-scoped, row-level security.
-- Approved in the session of 2026-12-13; proposal: docs/designs/t4.1-service-versions-migration.md.
-- A version is unique per (service, exact version string), case-sensitive
-- (REQ-VER-001). The sort key is computed by the domain (glossary section 3).

CREATE TABLE service_versions (
  id              uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id       uuid        NOT NULL REFERENCES tenants (id),
  project_id      uuid        NOT NULL,
  service_id      uuid        NOT NULL,
  version         text        NOT NULL COLLATE "C"
                  CONSTRAINT service_versions_version_shape CHECK (version ~ '^[0-9A-Za-z][0-9A-Za-z._+~-]{0,127}$'),
  sort_parseable  boolean     NOT NULL,
  sort_key        text        NOT NULL COLLATE "C"
                  CONSTRAINT service_versions_sort_key_length CHECK (char_length(sort_key) <= 1024),
  release_notes   text        CONSTRAINT service_versions_notes_length CHECK (char_length(release_notes) <= 65536),
  tags            jsonb       NOT NULL DEFAULT '{}' CONSTRAINT service_versions_tags_rule CHECK (tags_valid(tags)),
  archived        boolean     NOT NULL DEFAULT false,
  created_at      timestamptz NOT NULL DEFAULT now(),
  created_by_kind text        NOT NULL CHECK (created_by_kind IN ('user', 'apiKey')),
  created_by_id   text        NOT NULL CHECK (char_length(created_by_id) <= 255),
  created_by_name text        NOT NULL CHECK (char_length(created_by_name) <= 255),
  updated_at      timestamptz,
  -- Who and when archived or restored (the contract says both are audited).
  archive_changed_at      timestamptz,
  archive_changed_by_kind text CHECK (archive_changed_by_kind IN ('user', 'apiKey')),
  archive_changed_by_id   text CHECK (char_length(archive_changed_by_id) <= 255),
  archive_changed_by_name text CHECK (char_length(archive_changed_by_name) <= 255),
  -- A version belongs to a service of the same tenant and project.
  FOREIGN KEY (tenant_id, project_id, service_id) REFERENCES services (tenant_id, project_id, id),
  UNIQUE (tenant_id, id),
  UNIQUE (service_id, version)
);
SELECT enable_tenant_rls('service_versions');
CREATE INDEX service_versions_created_idx ON service_versions (tenant_id, service_id, created_at DESC, id);
CREATE INDEX service_versions_order_idx   ON service_versions (tenant_id, service_id, sort_parseable DESC, sort_key, id);
CREATE INDEX service_versions_tags_idx    ON service_versions USING gin (tags jsonb_path_ops);
