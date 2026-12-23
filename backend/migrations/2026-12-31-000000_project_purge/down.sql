DROP FUNCTION purge_project(uuid, timestamptz);

CREATE OR REPLACE FUNCTION sbom_files_immutable() RETURNS trigger LANGUAGE plpgsql AS
  $$ BEGIN RAISE EXCEPTION 'sbom_files rows are immutable'; END $$;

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
    IF TG_OP = 'DELETE' THEN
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

DROP FUNCTION is_table_owner(oid);
