-- Webhooks for releases (REQ-WHK-001 to 011, ADR 0028,
-- docs/designs/webhooks.md). Approved by the user on 2026-12-26. Expand only.

-- The address (`url`) is a secret kept in clear text: it is never returned,
-- logged or copied into the change history. The signing secret is not stored.
CREATE TABLE webhooks (
  id                 uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id          uuid        NOT NULL REFERENCES tenants (id),
  project_id         uuid        NOT NULL,
  name               text        NOT NULL
                     CONSTRAINT webhooks_name_shape CHECK (char_length(name) BETWEEN 1 AND 120 AND name ~ '^\S(.*\S)?$'),
  url                text        NOT NULL CONSTRAINT webhooks_url_length CHECK (char_length(url) <= 2000),
  host               text        NOT NULL CONSTRAINT webhooks_host_length CHECK (char_length(host) <= 300),
  url_changed_at     timestamptz NOT NULL,
  events             text[]      NOT NULL
                     CONSTRAINT webhooks_events_rule CHECK (cardinality(events) BETWEEN 1 AND 3
                       AND events <@ ARRAY['release.recorded', 'release.rolledBack', 'release.corrected']),
  active             boolean     NOT NULL DEFAULT true,
  -- Set when the webhook switched itself off.
  paused_at          timestamptz,
  failures_in_a_row  integer     NOT NULL DEFAULT 0 CHECK (failures_in_a_row >= 0),
  created_at         timestamptz NOT NULL DEFAULT now(),
  created_by_kind    text        NOT NULL CHECK (created_by_kind IN ('user', 'apiKey')),
  created_by_id      text        NOT NULL CHECK (char_length(created_by_id) <= 255),
  created_by_name    text        NOT NULL CHECK (char_length(created_by_name) <= 255),
  updated_at         timestamptz,
  FOREIGN KEY (tenant_id, project_id) REFERENCES projects (tenant_id, id),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, project_id, name)
);
SELECT enable_tenant_rls('webhooks');

CREATE TABLE webhook_deliveries (
  id               uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id        uuid        NOT NULL REFERENCES tenants (id),
  webhook_id       uuid        NOT NULL,
  stage_event_id   uuid        NOT NULL,
  type             text        NOT NULL
                   CHECK (type IN ('release.recorded', 'release.rolledBack', 'release.corrected')),
  state            text        NOT NULL DEFAULT 'waiting'
                   CHECK (state IN ('waiting', 'succeeded', 'failed')),
  attempts         integer     NOT NULL DEFAULT 0 CHECK (attempts >= 0),
  last_status_code integer     CHECK (last_status_code BETWEEN 100 AND 999),
  last_error       text        CHECK (last_error IN ('status', 'redirect', 'timeout',
                     'connectionFailed', 'certificateNotTrusted', 'addressNotAllowed',
                     'switchedOff', 'queueFull')),
  created_at       timestamptz NOT NULL,
  finished_at      timestamptz,
  FOREIGN KEY (tenant_id, webhook_id) REFERENCES webhooks (tenant_id, id) ON DELETE CASCADE,
  FOREIGN KEY (tenant_id, stage_event_id) REFERENCES stage_events (tenant_id, id)
);
SELECT enable_tenant_rls('webhook_deliveries');
CREATE INDEX webhook_deliveries_newest_idx ON webhook_deliveries
  (tenant_id, webhook_id, created_at DESC, id);

-- Delivery jobs share the queue (ADR 0006). The index leads with the kind, so
-- neither kind's claim scans past the other's due jobs.
ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check
  CHECK (kind IN ('parse_sbom', 'deliver_webhook')) NOT VALID;
ALTER TABLE jobs VALIDATE CONSTRAINT jobs_kind_check;
CREATE INDEX jobs_due_by_kind_idx ON jobs (kind, run_after, created_at)
  WHERE status IN ('queued', 'running');

-- The history leaves out the address and the worker's count of failures. A
-- changed address shows as `url_changed_at`.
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
    'requirement_at_event', 'supersedes', 'url', 'failures_in_a_row'])
  $$;

-- As before, and a webhook is named in the subject.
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
    CASE WHEN TG_TABLE_NAME IN ('stages', 'train_milestones', 'webhooks') THEN entry ->> 'name' ELSE of_stage END);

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

CREATE TRIGGER webhooks_history AFTER INSERT OR UPDATE OR DELETE ON webhooks
  FOR EACH ROW EXECUTE FUNCTION record_change('webhook');

-- As before, and the project's webhooks, deliveries and their jobs go too.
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
  hooks uuid[];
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

  hooks := ARRAY(SELECT w.id FROM webhooks w
    WHERE w.tenant_id = tenant AND w.project_id = target FOR UPDATE);
  DELETE FROM jobs j USING webhook_deliveries d
    WHERE j.tenant_id = tenant AND j.kind = 'deliver_webhook'
      AND d.tenant_id = tenant AND d.webhook_id = ANY(hooks)
      AND j.payload ->> 'deliveryId' = d.id::text;
  DELETE FROM webhook_deliveries d WHERE d.tenant_id = tenant AND d.webhook_id = ANY(hooks);
  DELETE FROM webhooks w WHERE w.tenant_id = tenant AND w.project_id = target;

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

-- Removes one batch and returns how many rows it was: deliveries older than 30
-- days and finished delivery jobs older than 7 (REQ-WHK-008). Tenant by tenant
-- under the tenant policy, as `purge_change_log`.
CREATE FUNCTION purge_webhook_deliveries(max_rows integer) RETURNS bigint
  LANGUAGE plpgsql
  STRICT
  SECURITY DEFINER
  SET search_path = public, pg_temp
  AS $$
DECLARE
  of_tenant uuid;
  callers text := coalesce(current_setting('app.tenant_id', true), '');
  removed bigint := 0;
  here bigint;
BEGIN
  IF max_rows NOT BETWEEN 1 AND 10000 THEN
    RAISE EXCEPTION 'max_rows must be between 1 and 10000';
  END IF;
  FOR of_tenant IN SELECT id FROM tenants ORDER BY id LOOP
    PERFORM set_config('app.tenant_id', of_tenant::text, true);
    DELETE FROM webhook_deliveries WHERE id IN (
      SELECT d.id FROM webhook_deliveries d
       WHERE d.tenant_id = of_tenant AND d.created_at < now() - INTERVAL '30 days'
       LIMIT max_rows - removed);
    GET DIAGNOSTICS here = ROW_COUNT;
    removed := removed + here;
    DELETE FROM jobs WHERE id IN (
      SELECT j.id FROM jobs j
       WHERE j.tenant_id = of_tenant AND j.kind = 'deliver_webhook'
         AND j.status IN ('done', 'failed') AND j.updated_at < now() - INTERVAL '7 days'
       LIMIT max_rows - removed);
    GET DIAGNOSTICS here = ROW_COUNT;
    removed := removed + here;
    EXIT WHEN removed >= max_rows;
  END LOOP;
  PERFORM set_config('app.tenant_id', callers, true);
  RETURN removed;
END
$$;
REVOKE ALL ON FUNCTION purge_webhook_deliveries(integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION purge_webhook_deliveries(integer) TO tracersaurus_app;
