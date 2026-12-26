-- History is not deleted: with a `rolledBack` event stored, the check below
-- fails (it looks at every row, whatever row-level security says) and the
-- migration stays.
ALTER TABLE stage_events DROP CONSTRAINT stage_events_kind_check;
ALTER TABLE stage_events ADD CONSTRAINT stage_events_kind_check
  CHECK (kind IN ('planned', 'released', 'skipped'));
ALTER TABLE stage_events DROP CONSTRAINT stage_events_rolled_back_check;

CREATE OR REPLACE FUNCTION stage_status_on_version() RETURNS trigger
  LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
BEGIN
  UPDATE stage_status SET archived = NEW.archived WHERE service_version_id = NEW.id;
  RETURN NULL;
END $$;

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
   WHERE v.id = of_version AND e.stage_id = of_stage
     AND NOT EXISTS (SELECT 1 FROM stage_events n WHERE n.supersedes = e.id)
   ORDER BY CASE e.kind WHEN 'released' THEN 0 WHEN 'skipped' THEN 1 ELSE 2 END,
            CASE WHEN e.kind = 'released' THEN e.recorded_at END,
            CASE WHEN e.kind = 'released' THEN e.id END,
            e.recorded_at DESC, e.id DESC
   LIMIT 1;
END
  $$;

DROP TABLE stage_publications;
