# Retention of the change history (issue #244)

Status: approved by uid09552 on 2026-12-25 ([ADR 0027](../decisions/0027-change-history-retention.md)):
one retention period for the whole installation.

## Problem

`change_log` (ADR 0023) gets a row for every change and is never trimmed; only
deleting a project for good removes entries. It costs disk, backup time and
search index size. A generated tenant measured about 1,060 bytes per entry
including indexes (90,654 entries, 92 MB; `tests/scale.rs`). Those entries are
all small creations; edits of long release notes are larger, because each
version of a text is kept.

At that size, 1,000 changes a day are about 0.4 GB a year.

## Proposal

* Setting `change_log_retention_days`
  (`TRACERSAURUS_CHANGE_LOG_RETENTION_DAYS`). **Unset keeps everything**, so
  nothing is deleted on upgrade. Allowed: 30 to 36500; every command refuses to
  start with another value.
* **The database owner holds the period.** `tracersaurus migrate` writes the
  setting into the table `retention_settings` (one row; unset removes it). The
  application role can read it, not write it. So changing the period means
  running `migrate` again (compose and the Helm pre-upgrade job do so).
* The `worker` command runs the removal as its own task, apart from SBOM jobs:
  once at start, then every 24 hours; 10,000 rows per transaction with a short
  pause between, until a batch removes none. A failure is logged, retried
  after 5 minutes, and does not stop SBOM parsing. At shutdown the task is
  stopped; a batch is one statement, so it happens whole or not at all.
* Metrics: `change_log_purged_total` and `change_log_purge_failures_total`, on
  the worker's metrics listener where one is configured.
* The entry that records a permanent project deletion is kept (REQ-AUD-006).
* No API or MCP operation: the period is for the operator only (AGENTS.md rule
  11). `listChanges` and `list_changes` return fewer entries.
* Without a running worker (`worker.enabled=false` or zero replicas) nothing is
  removed.
* Deployment: only `migrate` needs the setting. Helm
  `migration.changeLogRetentionDays`, compose `CHANGE_LOG_RETENTION_DAYS`.

## Database (needs an approved migration)

The application role still cannot delete from `change_log`.

```sql
-- One batch. Returns the number removed; 0 when no period is set.
purge_change_log(max_rows integer) RETURNS bigint  -- STRICT, SECURITY DEFINER
```

* The period comes from `retention_settings`, never from the caller. An
  injected query can at most do early what the operator configured. The table
  has `CHECK (keep_days BETWEEN 30 AND 36500)`, and goes on the schema lint's
  list of global tables.
* The function visits each tenant in turn, sets `app.tenant_id` for the
  transaction and deletes under the existing `tenant_isolation` policy, oldest
  ID first through `change_log_newest_idx`; it restores the setting before it
  returns. **No new row-level security exception and no new index**, so
  nothing blocks writes during the migration.
* Cutoff: `at < now() - make_interval(days => keep_days)`.
* `max_rows` outside 1 to 10,000 is refused.
* `SET search_path = public, pg_temp`; `EXECUTE` revoked from `PUBLIC` and
  granted to `tracersaurus_app` (compose and Helm use one login for API and
  worker by default).
* Calling it is raw SQL outside the guardrail's allowance (`set_config` and
  recursive graph queries); ADR 0027 records the exception.

DELETE frees space for reuse; it does not shrink the files or the search index.

## Options not taken

| Option | Why not |
| --- | --- |
| Period passed by the caller | Anyone who can run SQL as the application could erase history down to the floor, even with retention off. |
| New `DELETE` policy for the owner | Needs an `UPDATE` policy too for row locks, or it silently removes nothing; widens the owner's rights. |
| Partitioning by month | Cheaper deletion, but rebuilds `change_log` (not expand-only). Reconsider if deletion is slow. |
| Per-tenant periods | Needs API and UI. Not asked for. |
| `DELETE` granted to the application role | Any query fault could erase the audit log. |

## Security

* Removing audit entries is the purpose, so only whoever holds the owner
  credentials sets the period.
* The function returns only a count and takes no tenant from the caller.
* Database backups keep removed entries until the backups themselves expire.

## Needs approval

1. ADR 0027 (Proposed): this decision. ADR 0023's "no retention limit yet" is
   updated to point to it.
2. REQ-AUD-008, in `docs/requirements/audit.md`: "An operator can set one
   retention period of 30 to 36500 days for the change history. Older entries
   are removed, except the record of a permanent project deletion. Without the
   setting everything is kept."
3. Scenarios in `features/audit.feature`:

   ```gherkin
   @REQ-AUD-008
   Scenario: Old history is removed after the retention period
     Given the retention period is 90 days
     And changes 91 and 89 days old in the tenants "acme" and "globex"
     When the worker removes old history
     Then only the changes 89 days old are left

   @REQ-AUD-008
   Scenario: Without a retention period everything is kept
     Given no retention period is set
     And a change 3650 days old
     When the worker runs
     Then the change is still there

   @REQ-AUD-008
   Scenario: A period under 30 days is refused
     Given the retention period is set to 29 days
     Then the service does not start
   ```

4. The migration above (`retention_settings` and the function).
5. The configuration key (a behavior change for operators).

## Tests, written first

* Postgres, migrated by an ordinary (not superuser) owner as in
  `an_ordinary_owner_can_use_the_search_index`: old entries of both tenants
  go, newer and project-deletion entries stay; the batch limit; nothing
  without a period, also on a direct call; the application role cannot delete
  entries or write the period; `change_log` policies unchanged.
* Configuration: bounds, and the key added to `KEYS`.
* Worker: the loop, its retry and its counters.

Scenarios 1 and 2 are carried by the Postgres tests, scenario 3 by a
configuration test. Guides to update: `configuration.md`, `operations.md`,
`helm.md`, `observability.md`. An older binary refuses a TOML file with the new
key, so remove it before a rollback.
