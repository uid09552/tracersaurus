# Goldfish review: project sprint schedules

The draft was reviewed by eight independent fresh-context general-purpose
reviewers, using the architecture, codebase details, scope, comprehension,
implementation readiness, structure, alternatives and writing lenses. The
registered EGM reviewer types were not available. Reviewers did not edit the
draft. This report is not human approval.

## Blocker

* The MCP contract was described but not specified exactly. Resolved by
  including both proposed tool entries and the complete expanded body schema.

Several reviewers called the absence of approval a blocker. It is a deliberate
gate, not an issue the drafter can resolve: implementation remains blocked
until a person approves the exact API, scenarios and migration.

## Major findings and disposition

* Database cross-row invariants lacked database enforcement. Added deferred
  constraint triggers, serialization, bounds and direct-write tests. Detailed
  SQL remains part of the migration to be approved before application.
* The response schema allowed inconsistent empty/nonempty states. Added a
  schema-level conditional and contract test requirement.
* GET did not document 403 and internal errors; precondition precedence and
  concurrent first creation were unclear. Added responses and explicit order.
* The stage timeline does not currently show ISO week numbers. Corrected the
  codebase claim and explicitly proposed adding them, with sprint labels on
  the stage-date table alternative.
* Adjustment confirmation, stale edits, archived projects, limits and retry
  needed scenarios. Added them, including an iX modal and preserving intent.
* Schedule reads could fan out without enough control, or stay stale after an
  edit. Added per-batch limits, cancellation, visible-item fetching and
  refetch triggers. A batch API was rejected for now because it adds a second
  new endpoint; the proposed limits preserve visible labels.
* The destructive downgrade lacked a recovery procedure. Added backup,
  quiescence, restoration and explicit data-loss window.
* UI dates need the mandated format. Specified `DD-MM-YYYY`; compact dates in
  the arithmetic example are not a UI format.

## Other decisions

The proposed GET retains 400 for malformed path input, matching existing path
operations; this is not a JSON-body error. The 128-segment limit is explicit
and tested rather than silent truncation. No JSON-on-project alternative is
adopted: normalized, tenant-scoped segments preserve relational constraints
and bounded historical changes without modifying the existing project row.
The proposed scenarios and requirement IDs remain subject to human approval
and collision checking, not assertions that requirements already exist.
