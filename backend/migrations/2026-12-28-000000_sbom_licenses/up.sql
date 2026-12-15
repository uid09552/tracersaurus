-- The distinct declared licenses of an SBOM revision, written by the worker
-- (task T7.3 follow-up). Expand only: existing rows get an empty list.
ALTER TABLE sboms
  ADD COLUMN licenses text[] NOT NULL DEFAULT '{}'
  CONSTRAINT sboms_licenses_count CHECK (cardinality(licenses) <= 200);
