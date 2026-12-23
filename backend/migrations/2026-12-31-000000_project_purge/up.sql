-- Permanent deletion of an archived project (ADR 0022, REQ-PROJ-009).
-- History stays append-only for the application role: it gets no new table
-- privilege. It may only run `purge_project`, which runs as the owner.

-- Whether the caller of a trigger function is the owner of the table.
CREATE FUNCTION is_table_owner(target oid) RETURNS boolean
  LANGUAGE sql STABLE
  AS $$ SELECT current_user = pg_get_userbyid(relowner) FROM pg_class WHERE oid = target $$;

-- SBOM files stay immutable; only the owner may delete them.
CREATE OR REPLACE FUNCTION sbom_files_immutable() RETURNS trigger LANGUAGE plpgsql AS
  $$
BEGIN
  IF TG_OP = 'DELETE' AND is_table_owner(TG_RELID) THEN
    RETURN OLD;
  END IF;
  RAISE EXCEPTION 'sbom_files rows are immutable';
END
$$;

CREATE OR REPLACE FUNCTION lock_project_sprint_schedule() RETURNS trigger
  LANGUAGE plpgsql
  AS $$
DECLARE
  target_tenant uuid;
  target_project uuid;
BEGIN
  IF TG_OP = 'UPDATE' AND
     (OLD.tenant_id, OLD.project_id) IS DISTINCT FROM
     (NEW.tenant_id, NEW.project_id) THEN
    RAISE EXCEPTION 'sprint schedule cannot move between projects'
      USING ERRCODE = '23514';
  END IF;
  IF TG_TABLE_NAME = 'project_sprint_schedules' THEN
    IF TG_OP = 'DELETE' AND NOT is_table_owner(TG_RELID) THEN
      RAISE EXCEPTION 'sprint schedule cannot be deleted'
        USING ERRCODE = '23514';
    END IF;
    IF TG_OP = 'UPDATE' AND NEW.revision <= OLD.revision THEN
      RAISE EXCEPTION 'sprint revision must increase'
        USING ERRCODE = '23514';
    END IF;
  END IF;
  IF TG_OP = 'DELETE' THEN
    target_tenant := OLD.tenant_id;
    target_project := OLD.project_id;
  ELSE
    target_tenant := NEW.tenant_id;
    target_project := NEW.project_id;
  END IF;
  PERFORM 1 FROM projects
    WHERE tenant_id = target_tenant AND id = target_project
    FOR UPDATE;
  IF NOT FOUND THEN
    RAISE EXCEPTION 'sprint project not found' USING ERRCODE = '23503';
  END IF;
  IF TG_OP = 'DELETE' THEN
    RETURN OLD;
  END IF;
  RETURN NEW;
END
$$;

-- Deletes one archived project of the transaction's tenant with everything it
-- holds. `expected` is the time of the ETag the caller has seen.
-- Returns 'deleted', 'missing', 'stale', 'not_archived' or 'depended_on'.
CREATE FUNCTION purge_project(target uuid, expected timestamptz) RETURNS text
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
REVOKE ALL ON FUNCTION purge_project(uuid, timestamptz) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION purge_project(uuid, timestamptz) TO tracersaurus_app;
