# ADR 0018: Release trains and milestones

* Status: Accepted
* Date: 2026-12-13
* Approver: max rgbg, in the session ("Implement it", "Ja"), with the defaults of the proposal: a train belongs to one project; an API key with role `user` may record `reachedAt`

## Context

Pipelines report service versions and stage events. Release train engineers also need the level above: "which service versions make up the train that ships in March, what are its milestones (code freeze, go/no-go), and where do we stand". They plan it in a calendar and a Gantt-like milestone view.

[ADR 0001](0001-domain-model.md) made the **service version** the release unit and left no object that groups service versions across services. The schedule ([schedule.md](../requirements/schedule.md)) knows only single planned and actual stage dates per service version. It has no time span, no milestone and no grouping. A validation of the requirements against this use case found three gaps: no grouping object, no milestones, no Gantt data.

Out of scope stays as decided (REQ-SCOPE-003, AGENTS.md rule 12): no workflow engine, no gates that block anything, no deployments.

## Decision (proposed)

**D1. New term: release train** (short: train). A train is a named, dated group of service versions in one project, such as `2027.03`. "Release" keeps its ADR 0001 meaning (a service version). The glossary gets the entry *Release train*, *Milestone* and *Train member*.

**D2. A train belongs to exactly one project** and is unique by name inside it (case-sensitive, like service names). It has a description, a planned `startDate` and `endDate` (plain dates, `endDate` not before `startDate`), and can be archived. It is created or updated idempotently by name (`PUT`), so a pipeline can call it on every run.

**D3. A train has members: service versions of the same project.** A service version can be in several trains. A train holds at most one version of each service (409 otherwise; remove first, then add). Adding the same member twice is a no-op. Members are added and removed by pipelines or people; removing changes nothing else. The member list carries the derived stage status and release time of each version, so "what was in train X" is one read.

**D4. Milestones belong to a train.** A milestone has a name (unique in the train), a free `kind` label (such as `code-freeze`), a `plannedDate`, and an optional `reachedAt` that a `user` or pipeline records. Reaching a milestone is a recorded fact; it blocks nothing. Derived state: `reached` with `reachedAt`; `open` otherwise; `late` is true when open and the date is before today (UTC), or reached on a later UTC date than planned (same rule as REQ-SCH-001).

**D5. Timeline read model for the Gantt view.** One read operation `getTimeline` returns, for a date range, the trains that overlap it with their bar (`startDate`, `endDate`), their milestones, and per stage a derived **stage window**: from the earliest planned date or actual time to the latest, across the train's members. Same range rules as the schedule (400 days, 422 beyond). It is derived, never stored.

**D6. Same roles and plumbing as the rest:** `viewer` and `user` read, `user` writes (including API keys with role `user`), every table has `tenant_id` and row-level security, a new use case has its REST operation and MCP tool in the same change (AGENTS.md rule 11), and writes are audited.

**D7. Deferred:** dependencies between milestones or trains, critical-path calculation, trains that span projects. They can be added later without changing D1 to D6.

## Options considered

* **A. Train as a label (tag) on service versions.** No new tables. But no dates, no milestones, no unique membership rule, and the tag has no owner. Rejected.
* **B. Train as a project-scoped object with members and milestones (D1 to D5).** Matches how release train engineers work, small schema, fits the existing tenancy and audit patterns. **Recommended.**
* **C. Cross-project train (portfolio level).** Needed by some organizations, but it breaks "a project groups services and stages" and the stage window needs one stage list. Larger change; deferred (D7) and can be layered on B.
* **D. Gantt as client-side computation from `getSchedule`.** Cheap, but milestones and train bars have no data source, and every client would repeat the window rule. Rejected.

## Consequences

* A migration adds `release_trains`, `train_members` and `train_milestones` (tenant-scoped, row-level security, composite foreign keys with `tenant_id`). It needs approval when the task starts.
* The contract grows by about seven operations; this is an `api/` change that needs approval of the exact diff ([proposal](../designs/release-trains-proposal.md)).
* T5.2 (calendar library ADR) must choose a library, or two, that covers calendar and Gantt; otherwise a second UI dependency needs its own approval.
* `getSchedule` stays as it is. The timeline is a separate read model, so existing requirements REQ-SCH-* remain valid.
