# Requirements: release trains, milestones and timeline (TRN)

* Status: Approved in the session
* Approver: max rgbg, in the session ("Implement it", "Ja")
* Task: T4.8 (issue to be created after approval)
* Scenarios: [features/trains.feature](features/trains.feature), [features/rollback-ui.feature](features/rollback-ui.feature)
* Sources: [ADR 0018](../decisions/0018-release-trains-and-milestones.md), [glossary](00-glossary.md) (Schedule, Late, Release time), [schedule.md](schedule.md)

A **release train** (train) is a named, dated group of service versions in one project. A **milestone** is a dated checkpoint of a train. A **stage window** is the span of dates a train's members have at one stage. New glossary entries: *Release train*, *Train member*, *Milestone*, *Stage window* (to be added to the glossary with approval of this file). "Release" keeps its meaning: a service version.

| ID | Requirement |
| --- | --- |
| REQ-TRN-001 | A `user` creates or updates a train by name with `PUT` (201 created, 200 updated, same body again changes nothing). Name 1 to 120 characters, unique in the project, case-sensitive; `startDate` and `endDate` are dates, `endDate` not before `startDate` (422). A viewer gets 403. |
| REQ-TRN-002 | A train is read by ID and listed per project, sorted by `startDate` (default), `endDate` or `name`, in pages, with filters `q`, `includeArchived` and `from`/`to` (overlap with the range). A train of another tenant is 404. |
| REQ-TRN-003 | A train can be archived and restored with `If-Match`; an archived train accepts no new members or milestones (409) and is hidden by default. |
| REQ-TRN-004 | A `user` adds a service version of the same project to a train with `PUT` on the member (201 added, 200 already a member). A service version of another project is 422; an unknown one or one of another tenant is 404. |
| REQ-TRN-005 | A train holds at most one version of each service: adding a second version of a service gets 409 and names the member in the way. Removing a member is `DELETE` (204, 404 if not a member) and changes nothing else. |
| REQ-TRN-006 | Listing a train's members returns each service version with service name, version, its derived stage status and release time. This answers "what was in train X". |
| REQ-TRN-007 | A service version lists the trains it is in. This answers "which trains contain this version". |
| REQ-TRN-008 | A `user` creates or updates a milestone of a train by name with `PUT` (idempotent): name 1 to 120 characters, unique in the train, `kind` a free label up to 40 characters, `plannedDate` a date. It may lie outside the train's dates; it does not move them. |
| REQ-TRN-009 | A `user` records `reachedAt` on a milestone (RFC 3339, defaults to server time). Recording it again with a different time needs a `reason` (422 without); there is no `If-Match`, the conditional write is done by the server. The audit event names the action, not the values. Reaching a milestone blocks nothing. |
| REQ-TRN-010 | Milestone state is derived: `reached` when `reachedAt` is set, else `open`. A milestone is `late` when it is open and `plannedDate` is before today (UTC), or it was reached on a later UTC date than planned. |
| REQ-TRN-011 | The timeline for a date range returns each train that overlaps it (bar `startDate` to `endDate`), its milestones in the range or all of them, and per stage a stage window: the earliest planned date or actual time to the latest, over the train's members; a stage without any date has no window. Filters: project, train, service. |
| REQ-TRN-012 | The timeline range follows REQ-SCH-004: `to` before `from`, or longer than 400 days, gets 422. The result is capped at 200 trains per request, with a `truncated` flag beyond that. |
| REQ-TRN-013 | The UI shows the timeline as a Gantt-like view (train bars, milestone markers, stage windows, a today line, late milestones marked), with the same filters kept in the URL, and a table alternative for accessibility. The release calendar (REQ-SCH-005) also shows milestones. |
| REQ-TRN-014 | The UI has a train page: dates, members with stage status, milestones with state, and the actions of REQ-TRN-004 to REQ-TRN-009 for a `user`. |
| REQ-TRN-015 | Every train, member and milestone write is audited; every operation has a REST route, an MCP tool and a cross-tenant test (second tenant gets 404). |
| REQ-TRN-016 | Out of scope: gates that block a promotion, automatic deployments, dependencies between milestones, critical-path calculation, trains across projects (ADR 0018 D7). |
| REQ-TRN-017 | A train member that is rolled back from a stage does not count as done at that stage, so the train is not "Released" and the version page does not tick the step. Approved by the user, 2026-12-26. |
