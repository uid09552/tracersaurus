-- Stage events (task T4.2). Tenant-scoped, row-level security, append-only.
-- Approved in the session of 2026-12-13; proposal: docs/designs/t4.2-stage-events-proposal.md.
-- An event is never updated or deleted (REQ-EVT-010): the application role has
-- no UPDATE or DELETE on these tables, and "superseded by" is derived.

CREATE TABLE stage_events (
  id                   uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id            uuid        NOT NULL REFERENCES tenants (id),
  project_id           uuid        NOT NULL,
  service_version_id   uuid        NOT NULL,
  stage_id             uuid        NOT NULL,
  kind                 text        NOT NULL CHECK (kind IN ('planned', 'released', 'skipped')),
  planned_date         date,
  actual_at            timestamptz,
  reason               text        CHECK (char_length(reason) BETWEEN 1 AND 1000),
  requirement_at_event text        CHECK (requirement_at_event IN ('mandatory', 'optional')),
  supersedes           uuid,
  source               text        NOT NULL CHECK (source IN ('ci', 'manual')),
  recorded_at          timestamptz NOT NULL,
  recorded_by_kind     text        NOT NULL CHECK (recorded_by_kind IN ('user', 'apiKey')),
  recorded_by_id       text        NOT NULL CHECK (char_length(recorded_by_id) <= 255),
  recorded_by_name     text        NOT NULL CHECK (char_length(recorded_by_name) <= 255),
  api_key_id           text        CHECK (char_length(api_key_id) <= 64),
  -- The fields each kind needs.
  CHECK (kind <> 'planned'  OR (planned_date IS NOT NULL AND actual_at IS NULL)),
  CHECK (kind <> 'released' OR (actual_at IS NOT NULL AND planned_date IS NULL)),
  CHECK (kind <> 'skipped'  OR (reason IS NOT NULL AND requirement_at_event IS NOT NULL AND planned_date IS NULL AND actual_at IS NULL)),
  CHECK (supersedes IS NULL OR reason IS NOT NULL),
  FOREIGN KEY (tenant_id, service_version_id) REFERENCES service_versions (tenant_id, id),
  FOREIGN KEY (tenant_id, project_id, stage_id) REFERENCES stages (tenant_id, project_id, id),
  -- A correction names an event of the same version and stage, and an event is superseded once.
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, id, service_version_id, stage_id),
  FOREIGN KEY (tenant_id, supersedes, service_version_id, stage_id) REFERENCES stage_events (tenant_id, id, service_version_id, stage_id),
  UNIQUE (supersedes)
);
SELECT enable_tenant_rls('stage_events');
REVOKE UPDATE, DELETE ON stage_events FROM tracersaurus_app;
CREATE INDEX stage_events_history_idx ON stage_events (tenant_id, service_version_id, recorded_at, id);
CREATE INDEX stage_events_project_idx ON stage_events (tenant_id, project_id, stage_id, kind);

CREATE TABLE stage_event_keys (
  tenant_id          uuid        NOT NULL REFERENCES tenants (id),
  service_version_id uuid        NOT NULL,
  idempotency_key    text        NOT NULL CHECK (char_length(idempotency_key) BETWEEN 8 AND 128),
  request            text        NOT NULL,
  event_id           uuid        NOT NULL,
  created_at         timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, service_version_id, idempotency_key),
  FOREIGN KEY (tenant_id, service_version_id) REFERENCES service_versions (tenant_id, id),
  FOREIGN KEY (tenant_id, event_id) REFERENCES stage_events (tenant_id, id)
);
SELECT enable_tenant_rls('stage_event_keys');
REVOKE UPDATE, DELETE ON stage_event_keys FROM tracersaurus_app;
