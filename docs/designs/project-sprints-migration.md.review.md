# Goldfish review: project sprint migration

Eight independent fresh-context general-purpose reviewers examined the
migration proposal through the architecture, codebase, scope, comprehension,
implementation-readiness, structure, alternatives and writing lenses. The EGM
reviewer types were unavailable. Reviewers did not edit the draft. This
report is not approval.

## Findings and disposition

* **Blocker: direct writes could change segments without advancing the ETag
  revision.** Added a revision bump for each segment mutation, a strictly
  increasing revision check for schedule updates, overflow failure and tests
  for direct writes and replay. The application still locks and validates
  before writing; revisions need not increase by exactly one.
* **Blocker: cross-resource ETag binding needed a concrete construction.**
  Specified a quoted value containing tenant UUID, project UUID and revision,
  with a separate empty marker, plus replay tests.
* **Major: direct deletes could reset a schedule.** Added a database rejection
  for schedule row deletion, while allowing segment replacement within a
  transaction. Test deletion and segment movement.
* **Major: recovery objectives were omitted.** Referenced the existing
  operations guide's stated RPO/RTO and restore test instead of inventing new
  targets. The downgrade is destructive and still requires operator backup
  and quiescence.
* **Major: the main design incorrectly said the migration added only tables and
  policies.** Corrected it to include functions and triggers.
* **Major: MCP result shape and replay tests needed precision.** Added the
  existing `structuredContent` envelope and cross-project/cross-tenant ETag
  checks. MCP input validation continues through the REST dispatcher.
* Test-first red/green runs, SQL execution, fresh/upgrade/N-1 tests, RLS,
  direct-write and recovery tests remain work to perform after approval; none
  has been claimed as passed. The migration SQL was unapproved at review time.

The revised SQL has not been independently re-reviewed or executed. Review
findings that the migration lacks approval were not defects to waive: approval
must come from a person. The user subsequently approved the exact migration
proposal separately.
