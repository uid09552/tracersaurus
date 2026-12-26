# Operations: backup, restore and alerts

Task T9.3.

## What to protect

All state is in PostgreSQL: tenants, users, projects, services, versions, stage events, trains, dependencies, packages, API keys (as hashes) and the stored SBOM files (`sbom_files`, the largest table). Nothing else needs a backup: the service, the worker and the frontend are stateless, and the identity provider has its own backup.

## Objectives

These are the targets this guide is written for. An installation can set its own; the mechanisms below support them.

| | Target | How it is met |
| --- | --- | --- |
| **RPO** (data lost at most) | 24 hours with the nightly dump; 5 minutes if WAL archiving or a managed database with point-in-time recovery is used | Nightly `pg_dump`, optionally continuous archiving |
| **RTO** (time to be serving again) | 1 hour for a database up to 100 GB | Restore into a new database, run `tracersaurus migrate`, start the service |

## Change history retention

The change history grows with every change, about 1 kB per entry with indexes (more for long release notes): 1,000 changes a day are about 0.4 GB a year. By default nothing is removed. To limit it, set `change_log_retention_days` for `tracersaurus migrate` (Helm `migration.changeLogRetentionDays`, compose `CHANGE_LOG_RETENTION_DAYS`) and run `migrate` again ([ADR 0027](../decisions/0027-change-history-retention.md)).

* The worker removes older entries when it starts and then daily. Without a running worker nothing is removed. The record of a permanent project deletion stays.
* Removed entries cannot be brought back, except from a backup, which keeps them until it expires.
* The space is reused by new entries; the files do not shrink.
* Watch `change_log_purge_failures_total`.
* Before rolling back to an older version, remove the key from a configuration file: an older binary refuses it.

## Webhooks

Off until `webhook_allowed_hosts` names hosts ([configuration.md](configuration.md), Helm `webhooks.*`). Give the service and the worker the same three `webhook_*` settings; the worker sends.

* **Egress.** The worker needs HTTPS to the allowed hosts, and the certificate authorities that sign their certificates. Limit its outgoing traffic to them, the database and DNS with a network policy or a firewall as a second line behind the server's own address checks. The chart has no egress policy. Proxy variables are not used.
* **Data.** Release data (project, service, version, stage, times, reason) leaves the system, to hosts you allowed and a `user` chose. Addresses are stored in clear text in the database, so protect it and its backups accordingly ([ADR 0028](../decisions/0028-outbound-webhooks.md)).
* **Failures.** An attempt has 10 seconds; a delivery is tried 10 times over about 3 hours. After 3 failed deliveries in a row a webhook switches itself off; its owner switches it on again. Delivery is at least once: receivers drop repeats by the `webhook-id` header.
* **Narrowing the allowlist** takes effect at the next attempt after a restart: waiting deliveries to a removed host fail as `addressNotAllowed`.
* **Retention.** The worker deletes deliveries after 30 days and finished delivery jobs after 7.
* **Watch** `webhook_deliveries_failed_total`, `webhook_delivery_retries_total` and `webhook_delivery_purge_failures_total`.
* **Updating and going back.** Migrate first, then service and worker; allow hosts after the update. Before going back to an older version, remove the `webhook_*` keys from a configuration file: an older binary refuses them.

## Backup

A custom-format dump of the application database, from a role that may read every table (the owner or a superuser; row-level security does not apply to the owner):

```sh
pg_dump --format=custom --no-owner --file "tracersaurus-$(date +%F).dump" "$DATABASE_URL_OWNER"
```

* Run it at least nightly, copy it off the database host, encrypt it at rest (it holds SBOMs and key hashes), and keep a few generations.
* Roles (`tracersaurus_app`, `tracersaurus_worker`, your login roles) belong to the cluster, not to the database. Keep the statements that create them with the installation (the migrations create the two group roles; login roles and `GRANT tracersaurus_worker TO ...` are yours).
* With a managed PostgreSQL service, use its snapshots and point-in-time recovery instead and test them the same way.

## Restore

1. Create an empty database and make sure the group roles exist (`tracersaurus migrate` on the empty database creates them, or create them first).
2. `pg_restore --exit-on-error --no-owner --dbname "$NEW_DATABASE_URL_OWNER" tracersaurus-YYYY-MM-DD.dump`
3. Recreate the login roles and the grants of your installation.
4. `tracersaurus migrate` against the restored database. It must do nothing if the dump is current, and it brings an older dump up to date.
5. Point the service and the worker at the new database, check `/readyz`, and open the UI.

### Restore test

`backend/crates/infrastructure/tests/restore.rs` runs steps 1 to 4 on a disposable database in every `make verify`: it dumps a database with data of two tenants, restores it into an empty one, checks the row counts, checks that migrating again changes nothing, and checks that the application role sees each tenant's own rows only (row-level security and grants survived). Do the same with a real dump of your installation at least every quarter, and write down the time it took: that is your measured RTO.

## Alerts

`deploy/alerts/tracersaurus.rules.yaml` holds Prometheus rules for bursts of 401, 403 and 429 answers, for a 5xx rate over 2 %, and for the worker (failed or retried jobs, missing metrics). The worker serves its metrics on `metrics_bind` (see `docs/guides/observability.md`, which lists the `worker_jobs_*` counters); scrape it as well as the service. The queue depth itself is not exported yet; failed and retried counters stand in for it.

### What to do when an alert fires {#alerts}

* **401 burst.** Check the identity provider (is it up, did keys rotate: the service refreshes the key set on an unknown `kid`, see `docs/decisions/0017-https-for-identity-provider-keys.md`). A burst from one address with API keys is a guesser; the service already blocks it per address and key. Look at the request log by `route` and `trace_id`.
* **403 burst.** A client uses a `viewer` key or token for writes, or roles in the tokens changed. Compare with the role claim configuration.
* **429 burst.** Either the per-address request limit (`rate_limit_per_minute`), the tenant write limit (`write_rate_per_minute`), the MCP call limit per key (`mcp_rate_per_minute`) or a tenant quota (`quota_*`): the problem body names which. Raise the limit for a legitimate pipeline, or find the runaway job.
* **5xx rate.** Check `/readyz`, the database (connections, disk, locks) and the log by `trace_id`.
* **Jobs failing or retrying.** Open the failed SBOM in the UI or `GET /sboms/{id}`: the `error` explains the reason. A file the parser rejects needs a corrected upload. Many retries without a bad file mean the worker cannot reach the database or lacks the grant `GRANT tracersaurus_worker TO <login role>`.
* **Worker silent.** Check the worker deployment and its `metrics_bind`; uploads stay `pending` while it is down and are picked up when it returns.
