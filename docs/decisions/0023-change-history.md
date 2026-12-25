# ADR 0023: Change history recorded by the database

* Status: Accepted
* Date: 2026-12-23
* Approver: uid09552, 2026-12-25
* Requested by: uid09552 ("an audit view so that all changes are seen")

## Context

Audit events went only to the server log: no old values, nothing to show in the
UI. Versions can be overwritten and dates moved, and people need to see what
was there before.

## Options

1. **Database triggers** write every change with old and new row values.
   Complete for every write path (REST, MCP, background worker); one place.
2. **Each use case** records its change. Explicit, but a new write path can
   forget it, and every use case must load the old values first.
3. **Event sourcing.** Changes the whole data design; far too large.

## Decision

Option 1. Table `change_log`, filled by the `SECURITY DEFINER` trigger function
`record_change` in the same transaction as the change.

* The application role may only read it; row-level security applies.
* The person is passed as transaction settings (`app.actor_*`) next to the
  tenant. The API sets it for each authenticated request; writes without a
  request (the SBOM worker) are recorded as `system`.
* A record removed and written again in one transaction is shown as one change.
* Permanent project deletion (ADR 0022) removes the project's history and
  leaves one entry.
* API keys and users are not recorded here: keys are private to their owner.

## Consequences

* One more insert per changed row, and a table that only grows unless an
  operator sets a retention period (ADR 0027).
* Changes made before the migration are not in it.
* A new table with user data needs its own trigger.
* Release notes are kept in every version of their text.
