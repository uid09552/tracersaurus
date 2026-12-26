# ADR 0027: Retention of the change history

* Status: Accepted
* Date: 2026-12-25
* Approver: uid09552, 2026-12-25

## Context

`change_log` (ADR 0023) gets a row for every change and is never trimmed: about
1,000 bytes per entry with indexes, 3.9 GB for 4 million entries (issue #244).
Removing audit entries touches a trust boundary: today the application role can
delete nothing. Design: [change-log-retention.md](../designs/change-log-retention.md).

## Options

1. **Keep everything.** No new code; disk, backups and search index only grow.
2. **One period for the installation, held by the database owner**, applied by
   a database function the worker calls.
3. **Period passed by the caller** of that function. Anyone who can run SQL as
   the application could erase history down to the floor, even with retention
   off.
4. **A new `DELETE` policy for the owner.** Row locks would need an `UPDATE`
   policy as well, or nothing is removed, silently.
5. **Partitioning by month.** Cheaper removal, but rebuilds `change_log`, which
   is not expand-only.
6. **Per-tenant periods.** Needs API and UI. Not asked for.

## Decision

Option 2. `tracersaurus migrate` writes `change_log_retention_days` into the
owner-only table `retention_settings`; unset removes it and keeps everything.
The worker calls `purge_change_log(max_rows)`, a `SECURITY DEFINER` function
that visits each tenant under the existing tenant policy. The record of a
permanent project deletion is kept.

Calling the function is raw SQL outside the database guardrail's allowance
(`set_config` and recursive graph queries); this ADR records the exception.

## Consequences

* Security: the application role still cannot delete from `change_log` or set
  the period. An injected query can at most do early what the operator
  configured. No new row-level security policy.
* Operations: changing the period means running `migrate` again. Without a
  running worker nothing is removed. Removal frees space for reuse but does not
  shrink files. Backups keep removed entries until they expire.
* Migration and rollout: expand only; nothing is removed on upgrade. An older
  binary refuses a configuration file with the new key.
