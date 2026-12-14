DROP INDEX packages_type_idx;
DROP INDEX packages_order_idx;
DROP INDEX packages_key_prefix_idx;
DROP INDEX packages_tags_idx;
DROP INDEX packages_namespace_trgm_idx;
DROP INDEX packages_name_trgm_idx;
ALTER TABLE packages DROP COLUMN rev;
