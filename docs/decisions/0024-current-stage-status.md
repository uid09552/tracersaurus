# 0024: Current stage status for reads at large scale

* Status: Accepted
* Date: 2026-12-23
* Approver: uid09552, 2026-12-25

## Context

The product must stay usable with very many versions (50 services with 10 000
versions each). The staging board derived every cell from all events of all
versions: 1.5 million rows and 12 s for one page.

## Options

1. Aggregate the events in SQL on every read. No new data, but the work still
   grows with the number of versions.
2. A table `stage_status` with one row per version and stage, holding the
   derived state, kept by database triggers. A board cell is then two index
   lookups.
3. A cache in the service. Stale between instances, and a new component.

## Decision

Option 2. `stage_status` is derived data, under the same row-level security;
the application role can only read it. The board uses it to pick the few
versions that can appear in a cell, and the domain still derives the cell from
their events.

## Consequences

* The state rules exist twice, in `derive_status` and in the trigger. A test
  compares them.
* Every stage event costs one extra row write.
* The migration fills the table from existing events; on a large database it
  takes time and holds locks.

## Note: publications (2026-12-26)

Approved by the user, 2026-12-26 ([design](../designs/roll-back-release.md)). A version can be rolled back from a stage, so "released" no longer means "published there". A second derived table, `stage_publications`, holds one row for each period in which a version is published to a stage, under the same rules as `stage_status`: row-level security, read-only for the application role, kept by the same triggers. The current board picks `latestReleased` from its open periods; `stage_status` still gives `nextPlanned`. The period rules exist in `publications` of the domain and in the trigger, and the same test compares them. No technology or boundary is added.
