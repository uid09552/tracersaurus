-- Text search in the change history with an index (ADR 0025, issue #242).
--
-- Row-level security evaluates the tenant policy before LIKE, which keeps LIKE
-- from using an index. The function below reads the index itself, only for the
-- current tenant, and returns IDs. Callers read the entries under their policy.

CREATE INDEX change_log_search_idx ON change_log USING gin (search gin_trgm_ops);

-- FORCE binds the owner, whom the function runs as, to the tenant policy as
-- well. This lets the owner, and nobody else, read past it.
CREATE POLICY owner_search ON change_log FOR SELECT TO CURRENT_USER USING (true);

-- `pattern` is a lowered LIKE pattern. EXECUTE plans every call with its own
-- values: a rare text uses the index, a frequent one walks the newest entries.
CREATE FUNCTION search_change_log(
  pattern text, before_id bigint, of_entity text, of_project uuid, of_service uuid,
  of_version uuid, from_at timestamptz, to_at timestamptz, max_rows bigint
) RETURNS SETOF bigint
  LANGUAGE plpgsql
  STABLE
  SECURITY DEFINER
  ROWS 100
  SET search_path = public, pg_temp
  AS $$
BEGIN
  RETURN QUERY EXECUTE '
    SELECT id FROM change_log
     WHERE tenant_id = $1
       AND search LIKE $2
       AND ($3 IS NULL OR id < $3)
       AND ($4 IS NULL OR entity = $4)
       AND ($5 IS NULL OR project_id = $5)
       AND ($6 IS NULL OR service_id = $6)
       AND ($7 IS NULL OR service_version_id = $7)
       AND ($8 IS NULL OR at >= $8)
       AND ($9 IS NULL OR at < $9)
     ORDER BY id DESC
     LIMIT $10'
    USING current_tenant_id(), pattern, before_id, of_entity, of_project, of_service,
          of_version, from_at, to_at, max_rows;
END
$$;
REVOKE ALL ON FUNCTION search_change_log(
  text, bigint, text, uuid, uuid, uuid, timestamptz, timestamptz, bigint) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION search_change_log(
  text, bigint, text, uuid, uuid, uuid, timestamptz, timestamptz, bigint) TO tracersaurus_app;
