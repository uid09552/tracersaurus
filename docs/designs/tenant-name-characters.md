# Tenant names with uppercase letters and underscores

* **Status:** Approved by the session participant (supplied name `allow tenant _`)
  on 2026-12-21; not yet implemented.
* **Related:** [ADR 0015](../decisions/0015-tenant-provisioning.md),
  [tenant requirements](../requirements/tenants.md),
  [authentication design](auth-rbac-mcp.md).

## Problem and scope

Auth0 organization IDs can contain uppercase letters and underscores. They
cannot currently be used as tenant claims: both the domain validator and the
PostgreSQL constraint require lowercase DNS-label-shaped names. A tenant must
also be provisioned before its users can log in.

Allow uppercase ASCII letters and underscores without changing tenant selection,
roles, or isolation. This proposal is not an approval to use every identity
provider claim as a tenant: operators must establish that it is controlled by
the identity provider, represents the caller's authorized organization, and
cannot be changed by the caller.

## Proposed rules

* A tenant name is 3 to 63 ASCII characters, starts with a letter, ends with
  a letter or digit, and otherwise contains only letters, digits, hyphens and
  underscores: `^[A-Za-z][A-Za-z0-9_-]{1,61}[A-Za-z0-9]$`.
* Names are preserved and matched exactly, without case folding, trimming, or
  other normalization. `Acme` and `acme` are different tenants. A name from
  a token must exactly match a provisioned tenant name; similar names must not
  resolve to each other.
* Reserve every ASCII-case variant of `demo`, `admin`, `system`, `default`,
  and `public` at provisioning, by comparing the ASCII-lowercased input with
  that list. Dev mode still creates and uses exactly `demo`; normal
  authentication still rejects it. This avoids creating confusing lookalikes
  for reserved names. This rule does not rename or revoke any existing row;
  authentication of any pre-existing reserved row remains unchanged.
* Unknown names, invalid names, and tokens with missing or unknown roles stay
  forbidden. There is no automatic tenant provisioning and no new bypass.
* Names are no longer DNS labels. They must not be used as DNS names or
  assumed to be safe as identifiers in other systems.

The reserved-name handling and exact matching are approved in
[ADR 0021](../decisions/0021-tenant-name-characters.md).

## Data and rollout

No new tables. The `tenants` table remains the global tenant directory;
tenant-owned tables keep their UUID tenant keys, forced RLS and transaction
wrapper. Replace the existing `tenants_name_shape` check in a **new** migration,
not by editing an applied migration. Keep the 3-to-63 bound and all unrelated
constraints. Existing rows remain valid.

Proposed migration: set `tenants.name` to `text COLLATE "C"` and replace
`tenants_name_shape` with the new expression evaluated under `"C"` collation.
The existing unique constraint and parameterized lookups must use that column
collation, so equality and uniqueness distinguish ASCII case byte-for-byte.
The migration must verify the column and index collations and exercise both
lookup and uniqueness in PostgreSQL, including databases whose default
collation is not `"C"`; do not rely on regex ranges under the database default.
Changing column collation can rebuild indexes and take an exclusive lock:
measure and document lock duration on representative data. Tenant list ordering
may change; do not promise the prior locale-dependent order.

Run the new migration with the existing locked Helm pre-upgrade migration Job,
before deploying the new service. Old services must
continue to run against the expanded schema with old names. Do not provision
or use newly allowed names until all services that authenticate or provision
tenants are updated; an old service will reject those names. Rollback after
using such names needs operator intervention: first stop provisioning and
traffic for affected tenants, preserve a verified backup, and either restore a
pre-change backup after assessing data loss or deploy a compatible service
until an approved migration of those tenants is available. The down migration
must check all names against the old expression before changing anything and
fail explicitly if any do not match. It must not delete, rename, or silently
alter tenants. After the check passes, it restores the prior shape constraint
and prior collation; document and test the original database collation and
tenant-list ordering implications. Do not claim a rollback is safe until
backup and restore procedures have been tested.

## REST and MCP contract

No OpenAPI or MCP tool schema diff is proposed: `Me.tenant.name` is already
an unconstrained string. Its possible values expand to the names above.
Authentication and authorization remain enforced for both adapters.

## Draft requirements and scenarios

These changes to REQ-TEN-004, REQ-TEN-005 and REQ-AUTH-003 were approved
with this design.

```gherkin
@REQ-TEN-004 @REQ-AUTH-003
Scenario: A provisioned organization ID authenticates
  Given no tenant "org_AbC123" exists
  When an operator creates tenant "org_AbC123"
  Then the command succeeds
  And a valid token with tenant "org_AbC123" and role "user" gets 200 on GET /me
  And the response tenant name is "org_AbC123"

@REQ-TEN-005
Scenario Outline: Invalid and reserved tenant names are rejected
  When an operator creates tenant "<name>" outside dev mode
  Then the command fails and reports the rule
  And no tenant "<name>" is created
  Examples:
    | name   |
    | Demo   |
    | dEmO   |
    | ADMIN  |
    | System |
    | DEFAULT |
    | Public |
    | a      |
    | _acme  |
    | acme_  |
    | acme.1 |

@REQ-TEN-001 @REQ-AUTH-003
Scenario: Case-sensitive names select separate tenants
  Given tenants "Acme" and "acme" exist and each has a different project
  When a caller with a valid token for "Acme" lists projects
  Then only the "Acme" tenant's project is returned
  And requesting the "acme" tenant's project by ID returns 404

@REQ-AUTH-003
Scenario: A differently cased unknown tenant is forbidden
  Given tenant "org_AbC123" exists and tenant "org_abc123" does not
  When a valid token for tenant "org_abc123" requests GET /me
  Then the response status is 403
```

## Test-first and verification

First add failing domain tests for the newly allowed shape, length boundaries,
invalid characters, and all ASCII-case variants of the reserved names. Add
failing authentication and tenant-isolation tests for exact matching and the
new names, including REST, MCP, API-key ownership, unknown claims and the
normal-mode `demo` denial. Run the existing REST/MCP isolation harness with
case-distinct tenants. Add migration tests for empty databases, upgrades with old
rows, constraint rejection of invalid names, distinct case-sensitive names and
lookup under non-`"C"` database defaults. Exercise the N-1 application with old
names against the new schema, and confirm N-1 rejects new names. Test the
rollback guard both with and without newly allowed names present.

After approval, update the domain, CLI, authentication, new migration, the
Auth0 Action example's validation, and directly related guides and canonical
requirements. Do not change Auth0 user-editable metadata into a trusted tenant
source; retain a negative test that a user-editable tenant is ignored. The
existing example uses administrator-controlled `app_metadata`; using `org_id`
directly instead requires the operator to verify Auth0 organization-membership
and claim-issuance settings. Run targeted tests followed by `make verify`. The
release golden dataset is unaffected.

## Security and alternatives

* A01/A06/A07: tenant selection stays bound to a verified token or API-key
  owner. Exact-match, cross-tenant and reserved-name tests protect against
  confusion. A provider must issue the organization claim only for an
  authorized organization.
* A02/A05/A10: bounded ASCII input, database constraints, parameterized
  lookups and fail-closed behavior remain; no DNS-label assumption. Rollout
  must not send new names to old services.
* A03/A08/A09: no new dependency, token-validation change, secret logging or
  data rewriting. Keep existing audit and log redaction.
* No UI changes. The existing tenant display shows the exact name.
* Alternative: map provider organization IDs to existing valid tenant names
  in an administrator-controlled Action. It needs no schema change and remains
  usable today, but requires a mapping. Case-folding or replacing underscores
  was rejected because distinct provider IDs could collide.
