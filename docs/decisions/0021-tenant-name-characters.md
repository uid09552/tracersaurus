# ADR 0021: Tenant names with uppercase letters and underscores

* Status: Accepted
* Date: 2026-12-21
* Approver: session participant, supplied name `allow tenant _`
* Design: [tenant-name-characters.md](../designs/tenant-name-characters.md)
* Review: [tenant-name-characters.md.review.md](../designs/tenant-name-characters.md.review.md)

## Context

Identity-provider organization identifiers may contain uppercase letters and
underscores. Tenant names currently accept neither.

## Options

1. Expand tenant names while preserving exact identity.
2. Keep the existing rules and map provider identifiers to tenant names in an
   administrator-controlled identity-provider action.
3. Normalize provider identifiers by changing case or replacing characters.

## Decision

Choose option 1. Accept names matching
`^[A-Za-z][A-Za-z0-9_-]{1,61}[A-Za-z0-9]$`, and reserve ASCII-case variants
of `demo`, `admin`, `system`, `default`, and `public` at provisioning.
Compare names exactly; do not normalize. The validated claim still has to
identify a provisioned tenant, and tenant isolation and roles are unchanged.

Option 2 remains available but needs a managed mapping. Option 3 can merge
distinct identities and is rejected.

## Consequences

Expand the existing database check in a new migration and use PostgreSQL `"C"`
collation for exact ASCII name comparisons. Verify migration, locking,
compatibility, case-sensitive uniqueness, isolation, and guarded rollback as
specified in the design. Old binaries do not support newly permitted names;
do not provision them until all service instances are upgraded. Tenant-list
ordering may change. No API schema, dependency, or UI change is required.
