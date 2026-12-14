-- SBOM files and revisions (task T7.1). Tenant-scoped, row-level security.
-- Approved in the session of 2026-12-14: docs/designs/t7.1-sbom-upload.md.

-- The raw bytes, stored once per tenant and keyed by their SHA-256. Immutable.
CREATE TABLE sbom_files (
  tenant_id  uuid        NOT NULL REFERENCES tenants (id),
  content    bytea       NOT NULL CONSTRAINT sbom_files_size CHECK (octet_length(content) BETWEEN 1 AND 10485760),
  sha256     bytea       GENERATED ALWAYS AS (sha256(content)) STORED,
  media_type text        NOT NULL CHECK (media_type IN ('application/vnd.cyclonedx+json', 'application/spdx+json')),
  created_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, sha256)
);
SELECT enable_tenant_rls('sbom_files');

CREATE FUNCTION sbom_files_immutable() RETURNS trigger LANGUAGE plpgsql AS
  $$ BEGIN RAISE EXCEPTION 'sbom_files rows are immutable'; END $$;
CREATE TRIGGER sbom_files_immutable BEFORE UPDATE OR DELETE ON sbom_files
  FOR EACH ROW EXECUTE FUNCTION sbom_files_immutable();

-- One row per upload that changed something: a revision of a service version.
CREATE TABLE sboms (
  id                 uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id          uuid        NOT NULL REFERENCES tenants (id),
  service_version_id uuid        NOT NULL,
  file_sha256        bytea       NOT NULL,
  format             text        NOT NULL CHECK (format IN ('cyclonedx', 'spdx')),
  spec_version       text        CONSTRAINT sboms_spec_version_length CHECK (char_length(spec_version) <= 16),
  status             text        NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'parsed', 'failed')),
  component_count    integer     CHECK (component_count >= 0),
  error              jsonb,
  current            boolean     NOT NULL DEFAULT false,
  uploaded_at        timestamptz NOT NULL DEFAULT now(),
  uploaded_by_kind   text        NOT NULL CHECK (uploaded_by_kind IN ('user', 'apiKey')),
  uploaded_by_id     text        NOT NULL CHECK (char_length(uploaded_by_id) <= 255),
  uploaded_by_name   text        NOT NULL CHECK (char_length(uploaded_by_name) <= 255),
  FOREIGN KEY (tenant_id, service_version_id) REFERENCES service_versions (tenant_id, id),
  FOREIGN KEY (tenant_id, file_sha256)        REFERENCES sbom_files (tenant_id, sha256),
  CONSTRAINT sboms_failed_has_error  CHECK ((status = 'failed') = (error IS NOT NULL)),
  CONSTRAINT sboms_current_is_parsed CHECK (NOT current OR status = 'parsed'),
  UNIQUE (tenant_id, id)
);
SELECT enable_tenant_rls('sboms');
-- At most one current revision per version.
CREATE UNIQUE INDEX sboms_current_uq ON sboms (tenant_id, service_version_id) WHERE current;
-- listSboms, newest first.
CREATE INDEX sboms_list_idx ON sboms (tenant_id, service_version_id, uploaded_at DESC, id DESC);
CREATE INDEX sboms_file_idx ON sboms (tenant_id, service_version_id, file_sha256);

-- The link T6.2 left open: an SBOM dependency points at its revision.
ALTER TABLE dependencies
  ADD CONSTRAINT dependencies_sbom_fk FOREIGN KEY (tenant_id, sbom_id) REFERENCES sboms (tenant_id, id);
