-- Projects and their stages (task T2.1). Tenant-scoped, row-level security on both.
-- Approved in the session of 2026-12-13; proposal: docs/designs/t2.1-projects-migration.md.

-- Every label matches the contract's pattern and no label repeats.
CREATE FUNCTION labels_valid(items text[]) RETURNS boolean
  LANGUAGE sql IMMUTABLE
  AS $$ SELECT NOT EXISTS (SELECT 1 FROM unnest(items) AS l WHERE l !~ '^[a-z0-9][a-z0-9._-]{0,62}$')
           AND cardinality(items) = (SELECT count(DISTINCT l) FROM unnest(items) AS l) $$;

CREATE TABLE projects (
  id              uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id       uuid        NOT NULL REFERENCES tenants (id),
  name            text        NOT NULL
                  CONSTRAINT projects_name_shape CHECK (char_length(name) BETWEEN 1 AND 120 AND name ~ '^\S(.*\S)?$'),
  description     text        CONSTRAINT projects_description_length CHECK (char_length(description) <= 2000),
  labels          text[]      NOT NULL DEFAULT '{}'
                  CONSTRAINT projects_labels_rule CHECK (cardinality(labels) <= 20 AND labels_valid(labels)),
  archived        boolean     NOT NULL DEFAULT false,
  created_at      timestamptz NOT NULL DEFAULT now(),
  created_by_kind text        NOT NULL CHECK (created_by_kind IN ('user', 'apiKey')),
  created_by_id   text        NOT NULL CHECK (char_length(created_by_id) <= 255),
  created_by_name text        NOT NULL CHECK (char_length(created_by_name) <= 255),
  updated_at      timestamptz,
  UNIQUE (tenant_id, id),
  -- Case-sensitive, and archived projects keep their name (REQ-PROJ-003, REQ-PROJ-005).
  UNIQUE (tenant_id, name)
);
SELECT enable_tenant_rls('projects');
CREATE INDEX projects_labels_idx ON projects USING gin (labels);

CREATE TABLE stages (
  id                uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id         uuid        NOT NULL REFERENCES tenants (id),
  project_id        uuid        NOT NULL,
  name              text        NOT NULL
                    CONSTRAINT stages_name_shape CHECK (char_length(name) BETWEEN 1 AND 120 AND name ~ '^\S(.*\S)?$'),
  position          integer     NOT NULL CHECK (position >= 0),
  release_of_record boolean     NOT NULL DEFAULT false,
  archived          boolean     NOT NULL DEFAULT false,
  created_at        timestamptz NOT NULL DEFAULT now(),
  created_by_kind   text        NOT NULL CHECK (created_by_kind IN ('user', 'apiKey')),
  created_by_id     text        NOT NULL CHECK (char_length(created_by_id) <= 255),
  created_by_name   text        NOT NULL CHECK (char_length(created_by_name) <= 255),
  updated_at        timestamptz,
  -- A stage can only belong to a project of the same tenant.
  FOREIGN KEY (tenant_id, project_id) REFERENCES projects (tenant_id, id),
  UNIQUE (tenant_id, id),
  -- The flag is never on an archived stage (REQ-STAGE-006).
  CONSTRAINT stages_flag_not_archived CHECK (NOT (release_of_record AND archived))
);
SELECT enable_tenant_rls('stages');
-- Active stage names are unique per project.
CREATE UNIQUE INDEX stages_active_name_idx ON stages (project_id, lower(name)) WHERE NOT archived;
-- At most one flagged stage per project; the application keeps it at exactly one.
CREATE UNIQUE INDEX stages_one_flag_idx ON stages (project_id) WHERE release_of_record;
CREATE INDEX stages_project_idx ON stages (tenant_id, project_id, position);
