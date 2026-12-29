-- The range scan of getSchedule and listReleases read every stage event; these
-- find the planned and the released events of the range. Approved by the user
-- on 2026-12-28. Expand only.
CREATE INDEX stage_events_planned_date_idx
  ON stage_events (tenant_id, planned_date) WHERE kind = 'planned';
CREATE INDEX stage_events_released_at_idx
  ON stage_events (tenant_id, actual_at) WHERE kind = 'released';
