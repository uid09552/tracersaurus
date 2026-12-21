# Review: tenant-name characters

Eight fresh-context reviewers considered architecture, codebase consistency,
scope, comprehension, implementation readiness, structure, alternatives and
writing. This report is evidence for a decision, not approval.

## Blockers before implementation

* **Approval:** The tenant-model ADR, behavior, canonical Given/When/Then
  scenarios and new migration need human approval. The existing tenant
  requirement and examples reject `Acme` and `acme_co`; they remain unchanged.
* **Database identity:** The draft initially deferred a case-sensitive
  collation decision. It now proposes `"C"` on the name column and the shape
  check, and requires tests of uniqueness and lookup under non-`"C"` defaults.
  The migration and its compatibility still need verification before use.

## Major findings

* **Rollback and rolling deployment:** The draft now specifies a pre-upgrade
  migration, N-1 test, delayed provisioning of new names, a guarded down
  migration, and recovery options. Backup/restore and locking still need
  practical verification.
* **Reserved names:** The draft now specifies ASCII-only case-insensitive
  reservation on provisioning, examples, and exhaustive variant tests.
  It does not change the treatment of pre-existing rows.
* **Tenant isolation and provider trust:** The draft now calls for REST, MCP
  and API-key isolation tests, and preserves the rule that user-editable
  metadata is not a trusted tenant source. Direct use of an Auth0 organization
  claim is conditional on the operator verifying membership and issuance.
* **Affected files:** The draft includes the domain validator, database check,
  authentication, CLI, Auth0 Action example, guides and canonical requirements.

## Findings not adopted as blockers to a draft

Reviewers noted that no migration, failing tests or approved scenarios exist
yet. Those are expected at this stage: protected behavior and migration changes
must be approved before implementation, and test-first red runs follow scenario
approval. No OpenAPI schema edit or UI change was identified; the existing
tenant-name response is an unconstrained string.

## Open

The proposed `"C"` collation may change tenant-list sorting and take locks.
The exact migration, rollout, rollback and supported database configurations
need explicit approval and verification. The proposed case-insensitive
reservation is a behavioral choice for the approver, not a review decision.
