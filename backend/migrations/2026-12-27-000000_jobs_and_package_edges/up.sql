-- Job queue and package edges (tasks T7.2 and T7.3).
-- ADR 0006 (job queue in Postgres) and ADR 0005 (SBOM parsing), accepted in the
-- session of 2026-12-15.

-- The worker's login role is made a member of this group role by the operator:
--   GRANT tracersaurus_worker TO <login role of the worker>;
-- A member can claim jobs of every tenant (policy `worker_claim` below), and
-- nothing else outside its own tenant transactions.
DO $$
BEGIN
  IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'tracersaurus_worker') THEN
    CREATE ROLE tracersaurus_worker NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS;
  END IF;
EXCEPTION
  WHEN duplicate_object OR unique_violation THEN NULL;
END
$$;

CREATE TABLE jobs (
  id           uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
  tenant_id    uuid        NOT NULL REFERENCES tenants (id),
  kind         text        NOT NULL CHECK (kind IN ('parse_sbom')),
  -- IDs only, never secrets.
  payload      jsonb       NOT NULL,
  status       text        NOT NULL DEFAULT 'queued' CHECK (status IN ('queued', 'running', 'done', 'failed')),
  attempts     integer     NOT NULL DEFAULT 0 CHECK (attempts >= 0),
  max_attempts integer     NOT NULL DEFAULT 5 CHECK (max_attempts >= 1),
  run_after    timestamptz NOT NULL DEFAULT now(),
  locked_until timestamptz,
  last_error   text        CONSTRAINT jobs_last_error_length CHECK (char_length(last_error) <= 1000),
  created_at   timestamptz NOT NULL DEFAULT now(),
  updated_at   timestamptz NOT NULL DEFAULT now(),
  UNIQUE (tenant_id, id)
);
SELECT enable_tenant_rls('jobs');
-- The one cross-tenant exception: a worker claims, finishes and retries jobs of any tenant.
CREATE POLICY worker_claim ON jobs FOR ALL TO tracersaurus_worker USING (true) WITH CHECK (true);
-- Due queued jobs and jobs whose lease ran out, oldest first.
CREATE INDEX jobs_due_idx ON jobs (run_after, created_at) WHERE status IN ('queued', 'running');

-- What a package itself depends on, from the SBOM's dependency graph (T7.3).
-- `service_version_id` and `sbom_id` say which revision the edge belongs to.
CREATE TABLE package_edges (
  tenant_id          uuid NOT NULL REFERENCES tenants (id),
  service_version_id uuid NOT NULL,
  sbom_id            uuid NOT NULL,
  parent_package_id  uuid NOT NULL,
  child_package_id   uuid NOT NULL,
  PRIMARY KEY (tenant_id, sbom_id, parent_package_id, child_package_id),
  FOREIGN KEY (tenant_id, service_version_id) REFERENCES service_versions (tenant_id, id),
  FOREIGN KEY (tenant_id, sbom_id)            REFERENCES sboms (tenant_id, id),
  FOREIGN KEY (tenant_id, parent_package_id)  REFERENCES packages (tenant_id, id),
  FOREIGN KEY (tenant_id, child_package_id)   REFERENCES packages (tenant_id, id),
  CONSTRAINT package_edges_not_self CHECK (parent_package_id <> child_package_id)
);
SELECT enable_tenant_rls('package_edges');
CREATE INDEX package_edges_forward_idx ON package_edges (tenant_id, service_version_id, parent_package_id);
CREATE INDEX package_edges_back_idx ON package_edges (tenant_id, child_package_id);
