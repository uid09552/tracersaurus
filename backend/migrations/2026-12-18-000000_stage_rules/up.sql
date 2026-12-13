-- Stage rules per service (task T3.3, REQ-SVC-005 and REQ-SVC-006). Tenant-scoped,
-- row-level security. Expand only: a new table and one new column.
-- Proposal: docs/designs/t3.3-stage-rules-migration.md.

-- A rule points at a stage AND a service of the same project, enforced here.
CREATE UNIQUE INDEX services_project_id_key ON services (tenant_id, project_id, id);
CREATE UNIQUE INDEX stages_project_id_key   ON stages   (tenant_id, project_id, id);

-- Bumped by every setStageRules; it is the ETag of the rules.
ALTER TABLE services ADD COLUMN stage_rules_rev bigint NOT NULL DEFAULT 0;

CREATE TABLE stage_rules (
  tenant_id   uuid NOT NULL REFERENCES tenants (id),
  project_id  uuid NOT NULL,
  service_id  uuid NOT NULL,
  stage_id    uuid NOT NULL,
  requirement text NOT NULL CHECK (requirement IN ('mandatory', 'optional')),
  PRIMARY KEY (service_id, stage_id),
  FOREIGN KEY (tenant_id, project_id, service_id) REFERENCES services (tenant_id, project_id, id),
  FOREIGN KEY (tenant_id, project_id, stage_id)   REFERENCES stages   (tenant_id, project_id, id)
);
SELECT enable_tenant_rls('stage_rules');
CREATE INDEX stage_rules_stage_idx ON stage_rules (tenant_id, stage_id);
