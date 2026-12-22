# Project sprint schedules: migration proposal

Status: exact SQL approved by the user in the sprint design session; not yet
added or applied. It implements the schema design in
[project-sprints.md](project-sprints.md).

## Proposed `up.sql`

```sql
CREATE TABLE project_sprint_schedules (
  tenant_id       uuid        NOT NULL REFERENCES tenants (id),
  project_id      uuid        NOT NULL,
  end_exclusive   date        NOT NULL CHECK (end_exclusive BETWEEN DATE '0001-01-01' AND DATE '9999-12-31'),
  revision        bigint      NOT NULL CHECK (revision > 0),
  created_at      timestamptz NOT NULL DEFAULT now(),
  created_by_kind text        NOT NULL CHECK (created_by_kind IN ('user', 'apiKey')),
  created_by_id   text        NOT NULL CHECK (char_length(created_by_id) <= 255),
  created_by_name text        NOT NULL CHECK (char_length(created_by_name) <= 255),
  updated_at      timestamptz,
  PRIMARY KEY (tenant_id, project_id),
  FOREIGN KEY (tenant_id, project_id) REFERENCES projects (tenant_id, id)
);
SELECT enable_tenant_rls('project_sprint_schedules');

CREATE TABLE project_sprint_segments (
  tenant_id    uuid     NOT NULL REFERENCES tenants (id),
  project_id   uuid     NOT NULL,
  start_date   date     NOT NULL CHECK (start_date BETWEEN DATE '0001-01-01' AND DATE '9999-12-31'),
  start_number integer  NOT NULL CHECK (start_number BETWEEN 1 AND 2147483647),
  cycle_weeks  smallint NOT NULL CHECK (cycle_weeks BETWEEN 1 AND 52),
  PRIMARY KEY (tenant_id, project_id, start_date),
  FOREIGN KEY (tenant_id, project_id)
    REFERENCES project_sprint_schedules (tenant_id, project_id)
);
SELECT enable_tenant_rls('project_sprint_segments');

-- Serialize every schedule mutation on the project, including direct writes.
-- Moving rows to a different project is not a supported operation.
CREATE FUNCTION lock_project_sprint_schedule() RETURNS trigger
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

CREATE TRIGGER project_sprint_schedules_lock
  BEFORE INSERT OR UPDATE OR DELETE ON project_sprint_schedules
  FOR EACH ROW EXECUTE FUNCTION lock_project_sprint_schedule();
CREATE TRIGGER project_sprint_segments_lock
  BEFORE INSERT OR UPDATE OR DELETE ON project_sprint_segments
  FOR EACH ROW EXECUTE FUNCTION lock_project_sprint_schedule();

-- Any segment mutation advances the revision, including direct SQL writes.
CREATE FUNCTION bump_project_sprint_revision() RETURNS trigger
  LANGUAGE plpgsql
  AS $$
DECLARE
  target_tenant uuid;
  target_project uuid;
BEGIN
  IF TG_OP = 'DELETE' THEN
    target_tenant := OLD.tenant_id;
    target_project := OLD.project_id;
  ELSE
    target_tenant := NEW.tenant_id;
    target_project := NEW.project_id;
  END IF;
  UPDATE project_sprint_schedules SET revision = revision + 1
    WHERE tenant_id = target_tenant AND project_id = target_project;
  IF NOT FOUND THEN
    RAISE EXCEPTION 'sprint schedule not found' USING ERRCODE = '23503';
  END IF;
  RETURN NULL;
END
$$;

CREATE TRIGGER project_sprint_segments_bump_revision
  AFTER INSERT OR UPDATE OR DELETE ON project_sprint_segments
  FOR EACH ROW EXECUTE FUNCTION bump_project_sprint_revision();

CREATE FUNCTION check_project_sprint_schedule() RETURNS trigger
  LANGUAGE plpgsql
  AS $$
DECLARE
  target_tenant uuid;
  target_project uuid;
  horizon date;
  segment_count bigint;
  invalid boolean;
BEGIN
  IF TG_OP = 'DELETE' THEN
    target_tenant := OLD.tenant_id;
    target_project := OLD.project_id;
  ELSE
    target_tenant := NEW.tenant_id;
    target_project := NEW.project_id;
  END IF;

  SELECT end_exclusive INTO horizon
    FROM project_sprint_schedules
    WHERE tenant_id = target_tenant AND project_id = target_project;
  IF NOT FOUND THEN
    RETURN NULL;
  END IF;

  SELECT count(*) INTO segment_count FROM project_sprint_segments
    WHERE tenant_id = target_tenant AND project_id = target_project;
  IF segment_count < 1 OR segment_count > 128 THEN
    RAISE EXCEPTION 'invalid sprint segment count' USING ERRCODE = '23514';
  END IF;

  WITH ordered AS (
    SELECT start_date, start_number, cycle_weeks,
      lag(start_date) OVER (ORDER BY start_date) AS previous_start,
      lag(start_number) OVER (ORDER BY start_date) AS previous_number,
      lag(cycle_weeks) OVER (ORDER BY start_date) AS previous_weeks,
      lead(start_date, 1, horizon) OVER (ORDER BY start_date) AS next_start
    FROM project_sprint_segments
    WHERE tenant_id = target_tenant AND project_id = target_project
  )
  SELECT EXISTS (
    SELECT 1 FROM ordered
    WHERE start_date >= horizon
       OR (previous_start IS NULL AND start_number > 1000000)
       OR (previous_start IS NOT NULL AND (
         (start_date - previous_start) % (previous_weeks * 7) <> 0
         OR start_number::bigint <> previous_number::bigint
              + (start_date - previous_start) / (previous_weeks * 7)
       ))
       OR start_number::bigint
            + (LEAST(next_start, horizon) - start_date - 1) / (cycle_weeks * 7)
            > 2147483647
  ) INTO invalid;
  IF invalid THEN
    RAISE EXCEPTION 'invalid sprint schedule boundaries or numbering'
      USING ERRCODE = '23514';
  END IF;
  RETURN NULL;
END
$$;

CREATE CONSTRAINT TRIGGER project_sprint_schedules_consistent
  AFTER INSERT OR UPDATE OR DELETE ON project_sprint_schedules
  DEFERRABLE INITIALLY DEFERRED
  FOR EACH ROW EXECUTE FUNCTION check_project_sprint_schedule();
CREATE CONSTRAINT TRIGGER project_sprint_segments_consistent
  AFTER INSERT OR UPDATE OR DELETE ON project_sprint_segments
  DEFERRABLE INITIALLY DEFERRED
  FOR EACH ROW EXECUTE FUNCTION check_project_sprint_schedule();
```

The application still validates all user-facing rules and maps errors before
writing. The database checks defend the resulting stored structure, not
authorization or the UTC-today rule. A transaction that replaces multiple
segments can be temporarily incomplete; deferred checks see its final state.
Every schedule update must increase the revision; every segment mutation also
increments it. An operation may increment it more than once. Overflow aborts
the transaction rather than wrapping. Deleting a configured schedule is
forbidden, including by direct SQL; dropping the tables in a downgrade is
different. Trigger functions run with invoker privileges and tenant RLS.

## Proposed `down.sql`

```sql
DROP TABLE project_sprint_segments;
DROP TABLE project_sprint_schedules;
DROP FUNCTION check_project_sprint_schedule();
DROP FUNCTION bump_project_sprint_revision();
DROP FUNCTION lock_project_sprint_schedule();
```

Downgrade deletes all schedules. Follow the backup, quiescence and recovery
procedure in the design before rolling back. The migration is additive and
does not alter old tables, so the previous application can run against it.

## Verification before implementation

Write failing migration tests first. Test fresh and N-1
upgrade, N-1 against N schema, downgrade and restore; same-tenant and foreign
project foreign keys; both RLS policies including absent tenant; every numeric
and date bound; direct invalid inserts/updates/deletes at commit; valid
multi-row replacement in one transaction; concurrent first creation and
concurrent direct writes; direct deletion, segment moves, revision rollback
and revision overflow; revision/ETag changes through the application and
direct SQL; and ETag replay across projects and tenants.
Run the targeted migration tests, then `make verify`. No trigger or SQL has
been run yet. The initial independent review is recorded in
[project-sprints-migration.md.review.md](project-sprints-migration.md.review.md).
