-- Services (task T3.2). Tenant-scoped, row-level security.
-- Approved in the session of 2026-12-13; proposal: docs/designs/t3.2-services-migration.md.
-- Names are unique per project, case-sensitive, and archived services keep their
-- name (REQ-SVC-002). The purl is deliberately not unique.

-- Tags follow the contract: an object, at most 50 keys, keys matching the
-- pattern, string values up to 256 characters (REQ-SVC-004).
CREATE FUNCTION tags_valid(items jsonb) RETURNS boolean
  LANGUAGE sql IMMUTABLE
  AS $$ SELECT jsonb_typeof(items) = 'object'
           AND (SELECT count(*) FROM jsonb_object_keys(items)) <= 50
           AND NOT EXISTS (
             SELECT 1 FROM jsonb_each(items) AS t(k, v)
             WHERE k !~ '^[a-z0-9][a-z0-9._/-]{0,62}$'
                OR jsonb_typeof(v) <> 'string'
                OR char_length(v #>> '{}') > 256) $$;

CREATE TABLE services (
  id              uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id       uuid        NOT NULL REFERENCES tenants (id),
  project_id      uuid        NOT NULL,
  name            text        NOT NULL
                  CONSTRAINT services_name_shape CHECK (char_length(name) BETWEEN 1 AND 120 AND name ~ '^\S(.*\S)?$'),
  description     text        CONSTRAINT services_description_length CHECK (char_length(description) <= 2000),
  purl            text        CONSTRAINT services_purl_shape CHECK (char_length(purl) <= 1000 AND purl ~ '^pkg:[a-z][a-z0-9.+-]*/' AND purl !~ '@'),
  tags            jsonb       NOT NULL DEFAULT '{}' CONSTRAINT services_tags_rule CHECK (tags_valid(tags)),
  archived        boolean     NOT NULL DEFAULT false,
  created_at      timestamptz NOT NULL DEFAULT now(),
  created_by_kind text        NOT NULL CHECK (created_by_kind IN ('user', 'apiKey')),
  created_by_id   text        NOT NULL CHECK (char_length(created_by_id) <= 255),
  created_by_name text        NOT NULL CHECK (char_length(created_by_name) <= 255),
  updated_at      timestamptz,
  -- A service can only belong to a project of the same tenant.
  FOREIGN KEY (tenant_id, project_id) REFERENCES projects (tenant_id, id),
  UNIQUE (tenant_id, id),
  UNIQUE (project_id, name)
);
SELECT enable_tenant_rls('services');
CREATE INDEX services_project_idx ON services (tenant_id, project_id, name);
CREATE INDEX services_tags_idx ON services USING gin (tags jsonb_path_ops);
CREATE INDEX services_name_trgm_idx ON services USING gin (name gin_trgm_ops);
