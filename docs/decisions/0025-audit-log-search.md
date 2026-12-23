# ADR 0025: Text search in the audit log through a narrow database function

* Status: Proposed (accepted by merging the pull request that adds it)
* Date: 2026-12-23
* Requested by: uid09552 (issue #242)

## Context

Searching the audit log for a rare word took 1.1 s at 2 million entries (limit
500 ms). Row-level security evaluates the tenant policy before any operator
that is not leakproof. `LIKE` is not, so Postgres cannot use a trigram index
for it and reads every entry of the tenant.

## Options

1. **A `SECURITY DEFINER` function that applies the tenant itself** and returns
   only IDs. A second policy lets the table owner read `change_log`, so the
   index can be used inside the function.
2. **Require a time range or filter with every text search.** No new trust, but
   it takes away the search over the whole history, and a long range is as slow.
3. **A table of words** compared with `=`, which is leakproof. No new trust, but
   ten or more rows per entry, and parts of words are no longer found.
4. **Option 1 with a role of its own** as owner of the function. Narrower than
   the table owner, but handing over ownership needs role memberships that
   differ between Postgres versions and managed services.
5. **A higher limit.** The time keeps growing with the history.

## Decision

Option 1, held to these rules:

* `search_change_log` reads `change_log` only for `current_tenant_id()`; without
  a tenant it finds nothing.
* It returns IDs, never contents. The caller reads the entries by ID as the
  application role, under row-level security. A mistake in the function could
  not show an entry of another tenant.
* The policy `owner_search` is for `SELECT` and names the role that ran the
  migration. The application role is unaffected. The owner can already change
  or drop every policy, so this gives it no new power, but for this one table
  `FORCE` no longer protects against a service that wrongly connects as owner.
  The [guide](../guides/tenant-isolation.md) forbids that.
* Only the text search uses the function; the log without a text does not.

## Consequences

* If the table gets another owner later, the search stays correct and is slow
  again until the policy names the new owner.
* The index holds the entries of all tenants. Another tenant's entries are
  never returned, but many of them with the same word can make a search slower.
* A text of one or two characters has no trigram and cannot use the index.
* Each history entry costs an index update, and the index takes disk space.
