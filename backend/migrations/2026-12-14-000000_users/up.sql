-- Users (task T1.5, design section 4): one record per (tenant, issuer, subject),
-- created at first sight and refreshed on every request with a token. The role
-- and the time it was seen are what API keys later rely on.
CREATE TABLE users (
  id           uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id    uuid        NOT NULL REFERENCES tenants (id),
  issuer       text        NOT NULL CHECK (char_length(issuer) BETWEEN 1 AND 2048),
  subject      text        NOT NULL CHECK (char_length(subject) BETWEEN 1 AND 512),
  display_name text        NOT NULL CHECK (char_length(display_name) BETWEEN 1 AND 512),
  role         text        NOT NULL CHECK (role IN ('user', 'viewer')),
  role_seen_at timestamptz NOT NULL DEFAULT now(),
  created_at   timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, issuer, subject)
);
SELECT enable_tenant_rls('users');
