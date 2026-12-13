DROP TABLE IF EXISTS stage_rules;
ALTER TABLE services DROP COLUMN IF EXISTS stage_rules_rev;
DROP INDEX IF EXISTS stages_project_id_key;
DROP INDEX IF EXISTS services_project_id_key;
