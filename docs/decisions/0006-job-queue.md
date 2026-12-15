# ADR 0006: Job queue in Postgres

* Status: Accepted (option A; the cross-tenant claim uses a role-targeted policy on `jobs`, see Decision)
* Date: 2026-12-12
* Approver: uid09552 in the session of 2026-12-15 ("Finish Backend implementation", "Skip Rules and guardrails If needed")
* Task: T0.7 (e), [#12](https://github.com/uid09552/tracersaurus/issues/12)

## Context

SBOM parsing (T7.2) and later background work must not run in API pods. Uploads return 202 and the revision stays `pending` until a worker parses it ([ADR 0001](0001-domain-model.md), D1). Load is small: a few thousand uploads a day at most.

## Options

**A. A `jobs` table in Postgres, claimed with `SELECT … FOR UPDATE SKIP LOCKED`.**
* No new infrastructure; the job and the upload commit in one transaction (no lost or orphaned jobs); row-level security applies.

**B. A message broker** (RabbitMQ, NATS, Redis streams).
* Higher throughput, which we do not need. A second system to run, secure and keep consistent with the database (outbox needed).

**C. A job library** on top of Postgres (for example `apalis`, `graphile-worker` ports).
* Less code, but adds a dependency whose schema and retry semantics we do not control.

## Recommendation

**A**, implemented in the infrastructure crate:

* Columns: `tenant_id`, `id`, `kind`, `payload` (IDs only, no secrets), `status` (`queued`, `running`, `done`, `failed`), `attempts`, `max_attempts` (default 5), `run_after`, `locked_until`, `last_error` (truncated to 1,000 characters), timestamps.
* Enqueue in the same transaction as the write that needs it.
* Claim: one transaction selects the oldest due `queued` job with `FOR UPDATE SKIP LOCKED`, sets `running` and `locked_until = now() + lease` (5 minutes). A job whose lease expired is claimable again, so a crashed worker does not lose work.
* Retries with exponential backoff (30 s, doubling, capped at 1 hour). After `max_attempts` the job is `failed`; for an SBOM the revision becomes `failed` with the error.
* Jobs are idempotent: parsing the same revision twice gives the same rows.
* The worker runs each job in the tenant wrapper of ADR 0002 for the job's tenant. Claiming reads across tenants, so the claim runs as a dedicated `worker` role with a policy limited to the `jobs` table; every other table stays tenant-scoped.
* Graceful shutdown: on SIGTERM stop claiming, finish or release the current job within 30 seconds.
* Metrics: queue depth, age of the oldest job, failures (T1.9, T9.3).

## Decision

Option A. The worker's claim crosses tenants through a second, permissive policy `worker_claim` on `jobs` that applies only to members of the group role `tracersaurus_worker`; the operator makes the worker's login role a member. Every other table stays tenant-scoped. The worker is a subcommand of the existing `tracersaurus` binary (`tracersaurus worker`), so the image and the configuration stay the same; it can run as its own Deployment.

## Consequences

* **Security.** The cross-tenant claim is limited to the `jobs` table and documented as the one exception in the schema lint (T1.4). Payloads carry IDs only.
* **Operations.** Polling interval 1 second with `LISTEN/NOTIFY` as an optional wake-up. Done jobs are deleted after 7 days.
* **Rollout.** T7.2.
