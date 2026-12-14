-- Packages (task T6.1). Tenant-scoped, row-level security.
-- Approved in the session of 2026-12-14 by merging the proposal (#151):
-- docs/designs/t6.1-packages.md.
-- One row per package version per tenant, identified by its package key
-- (REQ-PURL-002): the normalized purl without qualifiers, or
-- nopurl:<type>/<name>@<version> when there is no usable purl.

-- Postgres marks convert_to and textsend as stable, so a generated column
-- cannot call them. The database encoding is fixed for the life of a database,
-- which makes this wrapper safe to declare immutable.
CREATE FUNCTION package_key_hash(key text) RETURNS bytea
  LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
  AS $$ SELECT sha256(convert_to(key, 'UTF8')) $$;

CREATE TABLE packages (
  id           uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id    uuid        NOT NULL REFERENCES tenants (id),
  key          text        NOT NULL CONSTRAINT packages_key_length CHECK (char_length(key) BETWEEN 1 AND 1500),
  -- The unique index is on a hash, so a long key cannot exceed the btree row limit.
  key_hash     bytea       GENERATED ALWAYS AS (package_key_hash(key)) STORED,
  purl         text        CONSTRAINT packages_purl_shape CHECK (char_length(purl) <= 1000 AND purl ~ '^pkg:[a-z][a-z0-9.+-]*/'),
  purl_missing boolean     NOT NULL,
  type         text        NOT NULL CONSTRAINT packages_type_length CHECK (char_length(type) BETWEEN 1 AND 64),
  namespace    text        CONSTRAINT packages_namespace_length CHECK (char_length(namespace) <= 512),
  name         text        NOT NULL CONSTRAINT packages_name_length CHECK (char_length(name) BETWEEN 1 AND 512),
  version      text        NOT NULL DEFAULT '' CONSTRAINT packages_version_length CHECK (char_length(version) <= 128),
  tags         jsonb       NOT NULL DEFAULT '{}' CONSTRAINT packages_tags_rule CHECK (tags_valid(tags)),
  created_at   timestamptz NOT NULL DEFAULT now(),
  -- A package has a purl exactly when it is not marked as missing one.
  CONSTRAINT packages_purl_consistent CHECK ((purl IS NULL) = purl_missing),
  UNIQUE (tenant_id, id),
  UNIQUE (tenant_id, key_hash)
);
SELECT enable_tenant_rls('packages');
