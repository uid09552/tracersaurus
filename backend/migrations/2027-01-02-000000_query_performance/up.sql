-- Reads with very many versions (ADR 0024).

-- An ID given as text, or NULL when it is none, so that comparisons use the
-- uuid indexes instead of casting every row to text.
CREATE FUNCTION as_uuid(value text) RETURNS uuid LANGUAGE sql IMMUTABLE PARALLEL SAFE AS
  $$
  SELECT CASE WHEN value ~ '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'
              THEN value::uuid END
  $$;

-- Versions, newest first: the existing order index serves the other direction.
CREATE INDEX service_versions_newest_idx
  ON service_versions (tenant_id, service_id, sort_parseable DESC, sort_key DESC, id DESC);
CREATE INDEX service_versions_age_idx
  ON service_versions (tenant_id, service_id, created_at, id);
DROP INDEX service_versions_created_idx;

CREATE INDEX change_log_entity_idx ON change_log (tenant_id, entity, id DESC);
-- One lowered text to search instead of three expressions per row.
ALTER TABLE change_log ADD COLUMN search text
  GENERATED ALWAYS AS (lower(subject || E'\n' || actor_name || E'\n' || changes::text)) STORED;

-- The derived state of each version on each stage, kept by the triggers below.
CREATE TABLE stage_status (
  tenant_id          uuid    NOT NULL REFERENCES tenants (id),
  service_id         uuid    NOT NULL,
  service_version_id uuid    NOT NULL,
  stage_id           uuid    NOT NULL,
  state              text    NOT NULL CHECK (state IN ('planned', 'released', 'skipped')),
  planned_date       date,
  actual_at          timestamptz,
  sort_parseable     boolean NOT NULL,
  sort_key           text    NOT NULL COLLATE "C",
  archived           boolean NOT NULL,
  PRIMARY KEY (service_version_id, stage_id),
  FOREIGN KEY (tenant_id, service_version_id)
    REFERENCES service_versions (tenant_id, id) ON DELETE CASCADE,
  FOREIGN KEY (tenant_id, stage_id) REFERENCES stages (tenant_id, id) ON DELETE CASCADE
);
SELECT enable_tenant_rls('stage_status');
REVOKE INSERT, UPDATE, DELETE ON stage_status FROM tracersaurus_app;

CREATE INDEX stage_status_released_idx ON stage_status
  (tenant_id, service_id, stage_id, actual_at DESC, sort_parseable DESC, sort_key DESC, service_version_id)
  WHERE state = 'released';
CREATE INDEX stage_status_planned_idx ON stage_status
  (tenant_id, service_id, stage_id, planned_date, sort_parseable, sort_key, service_version_id)
  WHERE state = 'planned';
CREATE INDEX stage_status_stage_idx ON stage_status (stage_id);

-- The same rules as `derive_status` in the domain: among the events nothing
-- supersedes, a release wins, then a skip, then the newest planned date.
-- PL/pgSQL, so that the statements are planned once per session and not on
-- every event of an import.
CREATE FUNCTION refresh_stage_status(of_version uuid, of_stage uuid) RETURNS void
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
REVOKE EXECUTE ON FUNCTION refresh_stage_status(uuid, uuid) FROM PUBLIC;

CREATE FUNCTION stage_status_on_event() RETURNS trigger
  LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
BEGIN
  IF TG_OP = 'DELETE' THEN
    PERFORM refresh_stage_status(OLD.service_version_id, OLD.stage_id);
  ELSE
    PERFORM refresh_stage_status(NEW.service_version_id, NEW.stage_id);
  END IF;
  RETURN NULL;
END $$;
CREATE TRIGGER stage_status_from_events AFTER INSERT OR UPDATE OR DELETE ON stage_events
  FOR EACH ROW EXECUTE FUNCTION stage_status_on_event();

CREATE FUNCTION stage_status_on_version() RETURNS trigger
  LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
BEGIN
  UPDATE stage_status SET archived = NEW.archived WHERE service_version_id = NEW.id;
  RETURN NULL;
END $$;
CREATE TRIGGER stage_status_from_versions AFTER UPDATE OF archived ON service_versions
  FOR EACH ROW WHEN (OLD.archived IS DISTINCT FROM NEW.archived)
  EXECUTE FUNCTION stage_status_on_version();

-- Fill from the events recorded so far. The owner is subject to the forced
-- row-level security, so lift it for the length of this transaction.
ALTER TABLE stage_events NO FORCE ROW LEVEL SECURITY;
ALTER TABLE service_versions NO FORCE ROW LEVEL SECURITY;
ALTER TABLE stage_status NO FORCE ROW LEVEL SECURITY;
SELECT refresh_stage_status(service_version_id, stage_id)
  FROM (SELECT DISTINCT service_version_id, stage_id FROM stage_events) AS pairs;
ALTER TABLE stage_status FORCE ROW LEVEL SECURITY;
ALTER TABLE service_versions FORCE ROW LEVEL SECURITY;
ALTER TABLE stage_events FORCE ROW LEVEL SECURITY;
