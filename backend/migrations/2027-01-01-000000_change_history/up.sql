-- Change history (ADR 0023, REQ-AUD-001 to REQ-AUD-007). Every write to the
-- tables below adds a row with old and new values, in the same transaction, so
-- no write path can leave it out. The application role can only read it.

CREATE TABLE change_log (
  id                 bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  tenant_id          uuid        NOT NULL REFERENCES tenants (id),
  at                 timestamptz NOT NULL DEFAULT now(),
  actor_kind         text        NOT NULL,
  actor_id           text        NOT NULL,
  actor_name         text        NOT NULL,
  entity             text        NOT NULL,
  -- Identifies the changed record, also for tables without an id.
  record_key         text        NOT NULL,
  operation          text        NOT NULL CHECK (operation IN ('create', 'update', 'delete')),
  project_id         uuid,
  service_id         uuid,
  service_version_id uuid,
  -- Readable name of the record at the time of the change.
  subject            text        NOT NULL,
  changes            jsonb       NOT NULL DEFAULT '{}'
);
SELECT enable_tenant_rls('change_log');
REVOKE INSERT, UPDATE, DELETE ON change_log FROM tracersaurus_app;
CREATE INDEX change_log_newest_idx  ON change_log (tenant_id, id DESC);
-- Every insert looks for a removal of the same record in its transaction.
CREATE INDEX change_log_removed_idx ON change_log (tenant_id, record_key) WHERE operation = 'delete';
CREATE INDEX change_log_project_idx ON change_log (tenant_id, project_id, id DESC);
CREATE INDEX change_log_service_idx ON change_log (tenant_id, service_id, id DESC);
CREATE INDEX change_log_version_idx ON change_log (tenant_id, service_version_id, id DESC);

-- A row without bookkeeping columns, IDs and empty fields.
CREATE FUNCTION change_fields(record jsonb) RETURNS jsonb LANGUAGE sql IMMUTABLE AS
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

CREATE FUNCTION record_change() RETURNS trigger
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
REVOKE ALL ON FUNCTION record_change() FROM PUBLIC;

DO $$
DECLARE
  tracked text[];
BEGIN
  FOREACH tracked SLICE 1 IN ARRAY ARRAY[
    ['projects', 'project'], ['stages', 'stage'], ['services', 'service'],
    ['stage_rules', 'stageRule'], ['service_versions', 'serviceVersion'],
    ['stage_events', 'stageEvent'], ['release_trains', 'releaseTrain'],
    ['train_members', 'trainMember'], ['train_milestones', 'milestone'],
    ['dependencies', 'dependency'], ['sboms', 'sbom'],
    ['project_sprint_segments', 'sprint']]
  LOOP
    EXECUTE format('CREATE TRIGGER %I AFTER INSERT OR UPDATE OR DELETE ON %I
      FOR EACH ROW EXECUTE FUNCTION record_change(%L)',
      tracked[1] || '_history', tracked[1], tracked[2]);
  END LOOP;
END
$$;
