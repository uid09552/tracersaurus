-- Retention of the change history (ADR 0027, REQ-AUD-008).
--
-- The application role still cannot delete from `change_log`. The period is
-- held by the owner (`tracersaurus migrate` writes it from the configuration),
-- and `purge_change_log` removes only what is older than it.

CREATE TABLE retention_settings (
  -- One row for the installation.
  id        boolean PRIMARY KEY DEFAULT true CHECK (id),
  keep_days integer NOT NULL CHECK (keep_days BETWEEN 30 AND 36500)
);
-- The owner's default privileges grant the application everything on new tables.
REVOKE INSERT, UPDATE, DELETE ON retention_settings FROM tracersaurus_app;

-- Removes one batch and returns how many rows it was; 0 without a period.
-- Tenant by tenant under the tenant policy, so no policy is needed for it.
-- The record of a permanent project deletion stays (REQ-AUD-006).
CREATE FUNCTION purge_change_log(max_rows integer) RETURNS bigint
  LANGUAGE plpgsql
  STRICT
  SECURITY DEFINER
  SET search_path = public, pg_temp
  AS $$
DECLARE
  cutoff timestamptz;
  of_tenant uuid;
  callers text := coalesce(current_setting('app.tenant_id', true), '');
  removed bigint := 0;
  here bigint;
BEGIN
  IF max_rows NOT BETWEEN 1 AND 10000 THEN
    RAISE EXCEPTION 'max_rows must be between 1 and 10000';
  END IF;
  SELECT now() - make_interval(days => keep_days) INTO cutoff FROM retention_settings;
  IF cutoff IS NULL THEN
    RETURN 0;
  END IF;
  FOR of_tenant IN SELECT id FROM tenants ORDER BY id LOOP
    PERFORM set_config('app.tenant_id', of_tenant::text, true);
    DELETE FROM change_log WHERE id IN (
      SELECT c.id FROM change_log c
       WHERE c.tenant_id = of_tenant AND c.at < cutoff
         AND NOT (c.entity = 'project' AND c.operation = 'delete')
       ORDER BY c.id
       LIMIT max_rows - removed);
    GET DIAGNOSTICS here = ROW_COUNT;
    removed := removed + here;
    EXIT WHEN removed >= max_rows;
  END LOOP;
  PERFORM set_config('app.tenant_id', callers, true);
  RETURN removed;
END
$$;
REVOKE ALL ON FUNCTION purge_change_log(integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION purge_change_log(integer) TO tracersaurus_app;
