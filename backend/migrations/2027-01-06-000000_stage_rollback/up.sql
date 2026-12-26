-- Rolling back releases (REQ-EVT-011 to 013, docs/designs/roll-back-release.md).
-- Approved by the user on 2026-12-26. Expand only.

-- A new kind of event. It needs a reason and the time it took effect.
ALTER TABLE stage_events DROP CONSTRAINT stage_events_kind_check;
ALTER TABLE stage_events ADD CONSTRAINT stage_events_kind_check
  CHECK (kind IN ('planned', 'released', 'skipped', 'rolledBack')) NOT VALID;
ALTER TABLE stage_events ADD CONSTRAINT stage_events_rolled_back_check
  CHECK (kind <> 'rolledBack'
         OR (reason IS NOT NULL AND actual_at IS NOT NULL AND planned_date IS NULL)) NOT VALID;
ALTER TABLE stage_events VALIDATE CONSTRAINT stage_events_kind_check;
ALTER TABLE stage_events VALIDATE CONSTRAINT stage_events_rolled_back_check;

-- One row for each period in which a version is published to a stage
-- (ADR 0024), kept by the triggers of `stage_status`.
CREATE TABLE stage_publications (
  tenant_id          uuid        NOT NULL REFERENCES tenants (id),
  service_id         uuid        NOT NULL,
  service_version_id uuid        NOT NULL,
  stage_id           uuid        NOT NULL,
  released_at        timestamptz NOT NULL,
  rolled_back_at     timestamptz,
  event_id           uuid        NOT NULL,
  sort_parseable     boolean     NOT NULL,
  sort_key           text        NOT NULL COLLATE "C",
  archived           boolean     NOT NULL,
  PRIMARY KEY (event_id),
  FOREIGN KEY (tenant_id, service_version_id)
    REFERENCES service_versions (tenant_id, id) ON DELETE CASCADE,
  FOREIGN KEY (tenant_id, stage_id) REFERENCES stages (tenant_id, id) ON DELETE CASCADE
);
SELECT enable_tenant_rls('stage_publications');
REVOKE INSERT, UPDATE, DELETE ON stage_publications FROM tracersaurus_app;
CREATE INDEX stage_publications_cell_idx ON stage_publications
  (tenant_id, service_id, stage_id, released_at DESC, sort_parseable DESC, sort_key DESC, service_version_id);
CREATE INDEX stage_publications_pair_idx ON stage_publications (service_version_id, stage_id);

-- The same rules as `derive_status` and `publications` in the domain. The state
-- ignores rollbacks: a release wins, the newest by actual time, then a skip,
-- then the newest planned date. A publication lasts from a release to the next
-- rollback by actual time, then `recorded_at`; of two releases with the same
-- time the later one counts.
CREATE OR REPLACE FUNCTION refresh_stage_status(of_version uuid, of_stage uuid) RETURNS void
  LANGUAGE plpgsql
  SECURITY DEFINER
  SET search_path = public, pg_temp
  AS $$
BEGIN
  DELETE FROM stage_status WHERE service_version_id = of_version AND stage_id = of_stage;
  INSERT INTO stage_status (tenant_id, service_id, service_version_id, stage_id, state,
                            planned_date, actual_at, sort_parseable, sort_key, archived)
  SELECT v.tenant_id, v.service_id, v.id, of_stage, e.kind, e.planned_date, e.actual_at,
         v.sort_parseable, v.sort_key, v.archived
    FROM service_versions v
    JOIN stage_events e ON e.tenant_id = v.tenant_id AND e.service_version_id = v.id
   WHERE v.id = of_version AND e.stage_id = of_stage AND e.kind <> 'rolledBack'
     AND NOT EXISTS (SELECT 1 FROM stage_events n WHERE n.supersedes = e.id)
   ORDER BY CASE e.kind WHEN 'released' THEN 0 WHEN 'skipped' THEN 1 ELSE 2 END,
            CASE WHEN e.kind = 'released' THEN e.actual_at END DESC,
            e.recorded_at DESC, e.id DESC
   LIMIT 1;

  DELETE FROM stage_publications WHERE service_version_id = of_version AND stage_id = of_stage;
  INSERT INTO stage_publications (tenant_id, service_id, service_version_id, stage_id,
                                  released_at, rolled_back_at, event_id,
                                  sort_parseable, sort_key, archived)
  SELECT v.tenant_id, v.service_id, v.id, of_stage, p.actual_at,
         CASE WHEN p.next_kind = 'rolledBack' THEN p.next_at END, p.id,
         v.sort_parseable, v.sort_key, v.archived
    FROM service_versions v
    JOIN (SELECT e.tenant_id, e.id, e.kind, e.actual_at,
                 lead(e.kind) OVER w AS next_kind, lead(e.actual_at) OVER w AS next_at
            FROM stage_events e
           WHERE e.service_version_id = of_version AND e.stage_id = of_stage
             AND e.kind IN ('released', 'rolledBack')
             AND NOT EXISTS (SELECT 1 FROM stage_events n WHERE n.supersedes = e.id)
          WINDOW w AS (ORDER BY e.actual_at, e.recorded_at, e.id)) p
      ON p.tenant_id = v.tenant_id
   WHERE v.id = of_version AND p.kind = 'released'
     AND (p.next_kind = 'released' AND p.next_at = p.actual_at) IS NOT TRUE;
END
  $$;

CREATE OR REPLACE FUNCTION stage_status_on_version() RETURNS trigger
  LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
BEGIN
  UPDATE stage_status SET archived = NEW.archived WHERE service_version_id = NEW.id;
  UPDATE stage_publications SET archived = NEW.archived WHERE service_version_id = NEW.id;
  RETURN NULL;
END $$;

-- Fill from the releases recorded so far. The owner is subject to the forced
-- row-level security, so lift it for the length of this transaction.
ALTER TABLE stage_events NO FORCE ROW LEVEL SECURITY;
ALTER TABLE service_versions NO FORCE ROW LEVEL SECURITY;
ALTER TABLE stage_status NO FORCE ROW LEVEL SECURITY;
ALTER TABLE stage_publications NO FORCE ROW LEVEL SECURITY;
SELECT refresh_stage_status(service_version_id, stage_id)
  FROM (SELECT DISTINCT service_version_id, stage_id FROM stage_events
         WHERE kind = 'released') AS pairs;
ALTER TABLE stage_publications FORCE ROW LEVEL SECURITY;
ALTER TABLE stage_status FORCE ROW LEVEL SECURITY;
ALTER TABLE service_versions FORCE ROW LEVEL SECURITY;
ALTER TABLE stage_events FORCE ROW LEVEL SECURITY;
