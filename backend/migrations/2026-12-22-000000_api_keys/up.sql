-- API keys (task T4.3, ADR 0007, design section 5). Tenant-scoped, row-level security.
-- Approved in the session ("T4.3 freigegeben"); deviation from the design, see below.
--
-- A key is `trsk_<id>_<secret>`. Only `sha256(secret)` is stored, computed by
-- Postgres at insert, so the secret never has to be kept or handled again.
--
-- Lookup before the tenant is known. The design proposed one narrow SECURITY
-- DEFINER function. That cannot work with FORCE ROW LEVEL SECURITY (the table
-- owner is subject to it), so the lookup uses a second table instead:
-- `api_key_index` maps the public key id to its tenant and holds nothing else.
-- It is a global table like `tenants` (the isolation lint lists it), is
-- insert-only for the application, and the key row itself is only ever read
-- inside the tenant transaction.

-- A key belongs to a user of the same tenant.
CREATE UNIQUE INDEX users_tenant_id_key ON users (tenant_id, id);

CREATE TABLE api_keys (
  id              text        PRIMARY KEY CHECK (id ~ '^[a-z2-7]{12}$'),
  tenant_id       uuid        NOT NULL REFERENCES tenants (id),
  user_id         uuid        NOT NULL,
  name            text        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 120),
  role            text        NOT NULL CHECK (role IN ('user', 'viewer')),
  key_hash        bytea       NOT NULL CHECK (octet_length(key_hash) = 32),
  created_at      timestamptz NOT NULL,
  created_by_kind text        NOT NULL CHECK (created_by_kind IN ('user', 'apiKey')),
  created_by_id   text        NOT NULL CHECK (char_length(created_by_id) <= 255),
  created_by_name text        NOT NULL CHECK (char_length(created_by_name) <= 255),
  expires_at      timestamptz NOT NULL,
  last_used_at    timestamptz,
  revoked_at      timestamptz,
  CHECK (expires_at > created_at),
  FOREIGN KEY (tenant_id, user_id) REFERENCES users (tenant_id, id)
);
SELECT enable_tenant_rls('api_keys');
CREATE INDEX api_keys_owner_idx ON api_keys (tenant_id, user_id, created_at DESC, id DESC);

CREATE TABLE api_key_index (
  id        text PRIMARY KEY CHECK (id ~ '^[a-z2-7]{12}$'),
  tenant_id uuid NOT NULL REFERENCES tenants (id)
);
REVOKE ALL ON api_key_index FROM PUBLIC;
REVOKE UPDATE, DELETE ON api_key_index FROM tracersaurus_app;
GRANT SELECT, INSERT ON api_key_index TO tracersaurus_app;
