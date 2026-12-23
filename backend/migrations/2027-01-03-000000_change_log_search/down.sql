DROP FUNCTION search_change_log(
  text, bigint, text, uuid, uuid, uuid, timestamptz, timestamptz, bigint);
DROP POLICY owner_search ON change_log;
DROP INDEX change_log_search_idx;
