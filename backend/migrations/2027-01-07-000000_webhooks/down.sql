-- Removes webhooks with their deliveries and jobs. History entries of them stay.

DROP FUNCTION purge_webhook_deliveries(integer);

CREATE OR REPLACE FUNCTION purge_project(target uuid, expected timestamptz) RETURNS text
  LANGUAGE plpgsql
  SECURITY DEFINER
  SET search_path = public, pg_temp
  AS $$
DECLARE
  tenant uuid := current_tenant_id();
  project record;
  versions uuid[];
  files bytea[];
BEGIN
  SELECT p.archived, coalesce(p.updated_at, p.created_at) AS changed_at INTO project
    FROM projects p WHERE p.tenant_id = tenant AND p.id = target FOR UPDATE;
  IF NOT FOUND THEN
    RETURN 'missing';
  END IF;
  IF project.changed_at <> expected THEN
    RETURN 'stale';
  END IF;
  IF NOT project.archived THEN
    RETURN 'not_archived';
  END IF;
  versions := ARRAY(SELECT v.id FROM service_versions v
    WHERE v.tenant_id = tenant AND v.project_id = target FOR UPDATE);
  IF EXISTS (SELECT 1 FROM dependencies d
      WHERE d.tenant_id = tenant AND d.target_service_version_id = ANY(versions)
        AND d.service_version_id <> ALL(versions)) THEN
    RETURN 'depended_on';
  END IF;

  DELETE FROM jobs j USING sboms s
    WHERE j.tenant_id = tenant AND s.tenant_id = tenant AND s.service_version_id = ANY(versions)
      AND j.payload ->> 'sbomId' = s.id::text;
  DELETE FROM package_edges e WHERE e.tenant_id = tenant AND e.service_version_id = ANY(versions);
  DELETE FROM dependencies d WHERE d.tenant_id = tenant AND d.service_version_id = ANY(versions);
  files := ARRAY(SELECT DISTINCT s.file_sha256 FROM sboms s
    WHERE s.tenant_id = tenant AND s.service_version_id = ANY(versions));
  DELETE FROM sboms s WHERE s.tenant_id = tenant AND s.service_version_id = ANY(versions);
  -- A file of another project with the same content stays.
  DELETE FROM sbom_files f WHERE f.tenant_id = tenant AND f.sha256 = ANY(files)
    AND NOT EXISTS (SELECT 1 FROM sboms s WHERE s.tenant_id = tenant AND s.file_sha256 = f.sha256);

  DELETE FROM train_members m WHERE m.tenant_id = tenant AND m.project_id = target;
  DELETE FROM train_milestones m USING release_trains t
    WHERE m.tenant_id = tenant AND t.tenant_id = tenant AND t.project_id = target
      AND m.train_id = t.id;
  DELETE FROM release_trains t WHERE t.tenant_id = tenant AND t.project_id = target;

  DELETE FROM stage_event_keys k WHERE k.tenant_id = tenant AND k.service_version_id = ANY(versions);
  DELETE FROM stage_events e WHERE e.tenant_id = tenant AND e.project_id = target;
  DELETE FROM service_versions v WHERE v.tenant_id = tenant AND v.project_id = target;
  DELETE FROM stage_rules r WHERE r.tenant_id = tenant AND r.project_id = target;
  DELETE FROM services s WHERE s.tenant_id = tenant AND s.project_id = target;
  DELETE FROM stages s WHERE s.tenant_id = tenant AND s.project_id = target;
  DELETE FROM project_sprint_segments s WHERE s.tenant_id = tenant AND s.project_id = target;
  DELETE FROM project_sprint_schedules s WHERE s.tenant_id = tenant AND s.project_id = target;
  DELETE FROM projects p WHERE p.tenant_id = tenant AND p.id = target;
  RETURN 'deleted';
END
$$;

DROP TABLE webhook_deliveries;
DROP TABLE webhooks;

CREATE OR REPLACE FUNCTION change_fields(record jsonb) RETURNS jsonb LANGUAGE sql IMMUTABLE AS
  $$
  SELECT jsonb_strip_nulls(record - ARRAY[
    'id', 'tenant_id', 'project_id', 'service_id', 'service_version_id', 'stage_id', 'train_id',
    'target_package_id', 'target_service_version_id', 'sbom_id', 'file_sha256', 'api_key_id',
    'created_at', 'created_by_kind', 'created_by_id', 'created_by_name',
    'updated_at', 'updated_by_kind', 'updated_by_id', 'updated_by_name',
    'added_at', 'added_by_kind', 'added_by_id', 'added_by_name',
    'uploaded_at', 'uploaded_by_kind', 'uploaded_by_id', 'uploaded_by_name',
    'recorded_at', 'recorded_by_kind', 'recorded_by_id', 'recorded_by_name',
    'archive_changed_at', 'archive_changed_by_kind', 'archive_changed_by_id',
    'archive_changed_by_name', 'sort_key', 'sort_parseable', 'rules_version', 'revision',
    'requirement_at_event', 'supersedes'])
  $$;

CREATE OR REPLACE FUNCTION record_change() RETURNS trigger
  LANGUAGE plpgsql
  SECURITY DEFINER
  SET search_path = public, pg_temp
  AS $$
DECLARE
  entry jsonb := to_jsonb(CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END);
  of_tenant uuid := (entry ->> 'tenant_id')::uuid;
  of_project uuid := (CASE WHEN TG_TABLE_NAME = 'projects' THEN entry ->> 'id' ELSE entry ->> 'project_id' END)::uuid;
  of_service uuid := (CASE WHEN TG_TABLE_NAME = 'services' THEN entry ->> 'id' ELSE entry ->> 'service_id' END)::uuid;
  of_version uuid := (CASE WHEN TG_TABLE_NAME = 'service_versions' THEN entry ->> 'id' ELSE entry ->> 'service_version_id' END)::uuid;
  of_train uuid := (CASE WHEN TG_TABLE_NAME = 'release_trains' THEN entry ->> 'id' ELSE entry ->> 'train_id' END)::uuid;
  op text := CASE TG_OP WHEN 'INSERT' THEN 'create' WHEN 'UPDATE' THEN 'update' ELSE 'delete' END;
  before jsonb := '{}';
  after jsonb := '{}';
  of_stage text;
  of_target text;
  label text;
  record_id text;
  prior jsonb;
  diff jsonb;
BEGIN
  -- Thousands per upload; the upload itself is recorded.
  IF TG_TABLE_NAME = 'dependencies' AND entry ->> 'source' = 'sbom' THEN
    RETURN NULL;
  END IF;
  IF of_train IS NOT NULL AND of_project IS NULL THEN
    SELECT t.project_id INTO of_project FROM release_trains t WHERE t.tenant_id = of_tenant AND t.id = of_train;
  END IF;
  IF of_version IS NOT NULL AND (of_service IS NULL OR of_project IS NULL) THEN
    SELECT v.service_id, v.project_id INTO of_service, of_project FROM service_versions v
      WHERE v.tenant_id = of_tenant AND v.id = of_version;
  END IF;

  IF TG_OP <> 'INSERT' THEN before := change_fields(to_jsonb(OLD)); END IF;
  IF TG_OP <> 'DELETE' THEN after := change_fields(to_jsonb(NEW)); END IF;

  IF entry ->> 'stage_id' IS NOT NULL THEN
    SELECT s.name INTO of_stage FROM stages s
      WHERE s.tenant_id = of_tenant AND s.id = (entry ->> 'stage_id')::uuid;
  END IF;

  -- A correction of a stage event shows what it replaces.
  IF TG_TABLE_NAME = 'stage_events' AND TG_OP = 'INSERT' AND entry ->> 'supersedes' IS NOT NULL THEN
    SELECT change_fields(to_jsonb(e)) INTO before FROM stage_events e
      WHERE e.tenant_id = of_tenant AND e.id = (entry ->> 'supersedes')::uuid;
    op := 'update';
  END IF;

  IF entry ->> 'target_package_id' IS NOT NULL THEN
    SELECT coalesce(p.purl, p.key) INTO of_target FROM packages p
      WHERE p.tenant_id = of_tenant AND p.id = (entry ->> 'target_package_id')::uuid;
  ELSIF entry ->> 'target_service_version_id' IS NOT NULL THEN
    SELECT concat_ws(' ', s.name, v.version) INTO of_target
      FROM service_versions v JOIN services s ON s.tenant_id = v.tenant_id AND s.id = v.service_id
      WHERE v.tenant_id = of_tenant AND v.id = (entry ->> 'target_service_version_id')::uuid;
  END IF;
  IF of_target IS NOT NULL THEN
    IF TG_OP <> 'DELETE' THEN after := after || jsonb_build_object('target', of_target); END IF;
    IF TG_OP <> 'INSERT' THEN before := before || jsonb_build_object('target', of_target); END IF;
  END IF;

  label := concat_ws(' ',
    concat_ws(' / ',
      CASE WHEN TG_TABLE_NAME = 'projects' THEN entry ->> 'name'
        ELSE (SELECT p.name FROM projects p WHERE p.tenant_id = of_tenant AND p.id = of_project) END,
      CASE WHEN TG_TABLE_NAME = 'services' THEN entry ->> 'name'
        ELSE (SELECT s.name FROM services s WHERE s.tenant_id = of_tenant AND s.id = of_service) END),
    CASE WHEN TG_TABLE_NAME = 'service_versions' THEN entry ->> 'version'
      ELSE (SELECT v.version FROM service_versions v WHERE v.tenant_id = of_tenant AND v.id = of_version) END,
    CASE WHEN TG_TABLE_NAME = 'release_trains' THEN entry ->> 'name'
      ELSE (SELECT t.name FROM release_trains t WHERE t.tenant_id = of_tenant AND t.id = of_train) END,
    CASE WHEN TG_TABLE_NAME IN ('stages', 'train_milestones') THEN entry ->> 'name' ELSE of_stage END);

  record_id := coalesce(entry ->> 'id', concat_ws(':', of_project, of_service, of_version, of_train,
    entry ->> 'stage_id', entry ->> 'start_date', entry ->> 'target_package_id'));

  -- A record removed and written again in one transaction is one change.
  IF TG_OP = 'INSERT' THEN
    DELETE FROM change_log c
      WHERE c.tenant_id = of_tenant AND c.entity = TG_ARGV[0] AND c.record_key = record_id
        AND c.operation = 'delete' AND c.at = now()
      RETURNING c.changes INTO prior;
    IF prior IS NOT NULL THEN
      SELECT coalesce(jsonb_object_agg(k, v -> 0), '{}') INTO before FROM jsonb_each(prior) AS e(k, v);
      op := 'update';
    END IF;
  END IF;

  SELECT coalesce(jsonb_object_agg(k, jsonb_build_array(before -> k, after -> k)), '{}') INTO diff
    FROM jsonb_object_keys(before || after) AS k
    WHERE (before -> k) IS DISTINCT FROM (after -> k);
  IF op = 'update' AND diff = '{}' THEN
    RETURN NULL;
  END IF;

  -- A project deleted for good takes its history along; the deletion stays.
  IF TG_TABLE_NAME = 'projects' AND TG_OP = 'DELETE' THEN
    DELETE FROM change_log c WHERE c.tenant_id = of_tenant AND c.project_id = of_project;
    diff := jsonb_build_object('name', jsonb_build_array(entry -> 'name', NULL));
  END IF;

  INSERT INTO change_log (tenant_id, actor_kind, actor_id, actor_name, entity, record_key,
      operation, project_id, service_id, service_version_id, subject, changes)
    VALUES (of_tenant,
      coalesce(nullif(current_setting('app.actor_kind', true), ''), 'system'),
      coalesce(current_setting('app.actor_id', true), ''),
      coalesce(nullif(current_setting('app.actor_name', true), ''), 'system'),
      TG_ARGV[0], record_id, op, of_project, of_service, of_version, label, diff);
  RETURN NULL;
END
$$;

DROP INDEX jobs_due_by_kind_idx;
-- The owner is subject to the forced row-level security; lift it to reach the
-- jobs of every tenant, for the length of this transaction.
ALTER TABLE jobs NO FORCE ROW LEVEL SECURITY;
DELETE FROM jobs WHERE kind = 'deliver_webhook';
ALTER TABLE jobs FORCE ROW LEVEL SECURITY;
ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check CHECK (kind IN ('parse_sbom'));
