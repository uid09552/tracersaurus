-- Release trains, members and milestones (tasks T4.9, T4.10). Tenant-scoped, row-level security.
-- Approved in the session of 2026-12-13 ("Implement it"); ADR 0018, docs/designs/release-trains-proposal.md.
-- A train belongs to one project; its name is unique there (case-sensitive). A member is a
-- service version of the same project, and a train holds one version per service.

CREATE UNIQUE INDEX service_versions_project_key ON service_versions (tenant_id, project_id, service_id, id);

CREATE TABLE release_trains (
  id              uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id       uuid        NOT NULL REFERENCES tenants (id),
  project_id      uuid        NOT NULL,
  name            text        NOT NULL COLLATE "C"
                  CONSTRAINT release_trains_name_shape CHECK (char_length(name) BETWEEN 1 AND 120 AND name ~ '^\S(.*\S)?$'),
  description     text        CONSTRAINT release_trains_description_length CHECK (char_length(description) <= 2000),
  start_date      date        NOT NULL,
  end_date        date        NOT NULL,
  archived        boolean     NOT NULL DEFAULT false,
  created_at      timestamptz NOT NULL DEFAULT now(),
  created_by_kind text        NOT NULL CHECK (created_by_kind IN ('user', 'apiKey')),
  created_by_id   text        NOT NULL CHECK (char_length(created_by_id) <= 255),
  created_by_name text        NOT NULL CHECK (char_length(created_by_name) <= 255),
  updated_at      timestamptz,
  CHECK (end_date >= start_date),
  FOREIGN KEY (tenant_id, project_id) REFERENCES projects (tenant_id, id),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, project_id, id),
  UNIQUE (project_id, name)
);
SELECT enable_tenant_rls('release_trains');
CREATE INDEX release_trains_start_idx ON release_trains (tenant_id, project_id, start_date, id);

CREATE TABLE train_members (
  tenant_id          uuid        NOT NULL REFERENCES tenants (id),
  project_id         uuid        NOT NULL,
  train_id           uuid        NOT NULL,
  service_id         uuid        NOT NULL,
  service_version_id uuid        NOT NULL,
  added_at           timestamptz NOT NULL DEFAULT now(),
  added_by_kind      text        NOT NULL CHECK (added_by_kind IN ('user', 'apiKey')),
  added_by_id        text        NOT NULL CHECK (char_length(added_by_id) <= 255),
  added_by_name      text        NOT NULL CHECK (char_length(added_by_name) <= 255),
  PRIMARY KEY (train_id, service_version_id),
  -- One version per service in a train.
  UNIQUE (train_id, service_id),
  -- Train and version are in the same tenant and the same project.
  FOREIGN KEY (tenant_id, project_id, train_id) REFERENCES release_trains (tenant_id, project_id, id),
  FOREIGN KEY (tenant_id, project_id, service_id, service_version_id) REFERENCES service_versions (tenant_id, project_id, service_id, id)
);
SELECT enable_tenant_rls('train_members');
CREATE INDEX train_members_version_idx ON train_members (tenant_id, service_version_id);

CREATE TABLE train_milestones (
  id              uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id       uuid        NOT NULL REFERENCES tenants (id),
  train_id        uuid        NOT NULL,
  name            text        NOT NULL COLLATE "C"
                  CONSTRAINT train_milestones_name_shape CHECK (char_length(name) BETWEEN 1 AND 120 AND name ~ '^\S(.*\S)?$'),
  kind            text        NOT NULL DEFAULT '' CHECK (char_length(kind) <= 40),
  planned_date    date        NOT NULL,
  reached_at      timestamptz,
  created_at      timestamptz NOT NULL DEFAULT now(),
  created_by_kind text        NOT NULL CHECK (created_by_kind IN ('user', 'apiKey')),
  created_by_id   text        NOT NULL CHECK (char_length(created_by_id) <= 255),
  created_by_name text        NOT NULL CHECK (char_length(created_by_name) <= 255),
  updated_at      timestamptz,
  FOREIGN KEY (tenant_id, train_id) REFERENCES release_trains (tenant_id, id),
  UNIQUE (tenant_id, id),
  UNIQUE (train_id, name)
);
SELECT enable_tenant_rls('train_milestones');
CREATE INDEX train_milestones_date_idx ON train_milestones (tenant_id, train_id, planned_date, id);
