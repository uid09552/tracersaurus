ALTER TABLE services
  DROP CONSTRAINT services_version_rule,
  DROP COLUMN version_pattern,
  DROP COLUMN version_format;
