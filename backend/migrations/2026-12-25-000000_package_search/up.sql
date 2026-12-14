-- Package search (task T8.1). Additive only.
-- Approved in the session of 2026-12-14 by merging the proposal (#156):
-- docs/designs/t8.1-package-search.md.
-- `rev` is the ETag counter of a package: getPackage returns it, and
-- updatePackageTags (T8.3) bumps it.
ALTER TABLE packages ADD COLUMN rev bigint NOT NULL DEFAULT 1;

-- name and namespace substring search, as for services and projects.
CREATE INDEX packages_name_trgm_idx      ON packages USING gin (name gin_trgm_ops);
CREATE INDEX packages_namespace_trgm_idx ON packages USING gin (namespace gin_trgm_ops);
-- Tag filters: `key:value` (containment) and `key` (any value, the `?` operator),
-- so the default operator class, not jsonb_path_ops.
CREATE INDEX packages_tags_idx           ON packages USING gin (tags);
-- purl search without a version is a prefix of the package key. Keys are ASCII
-- (percent-encoded), at most 1,500 characters.
CREATE INDEX packages_key_prefix_idx     ON packages (tenant_id, key text_pattern_ops);
-- type filter and the default order.
CREATE INDEX packages_order_idx          ON packages (tenant_id, name, version, id);
CREATE INDEX packages_type_idx           ON packages (tenant_id, type, name, id);
