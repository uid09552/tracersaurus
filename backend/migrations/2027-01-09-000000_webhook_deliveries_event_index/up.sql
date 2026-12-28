-- Deleting a stage event checks this foreign key; without an index every check
-- reads all deliveries (#270). Approved by the user on 2026-12-28. Expand only.
CREATE INDEX webhook_deliveries_stage_event_idx
  ON webhook_deliveries (tenant_id, stage_event_id);
