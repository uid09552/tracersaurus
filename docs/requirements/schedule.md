# Requirements: schedule, calendar and table (SCH)

* Status: Proposed
* Approver: — (record name and date here on approval)
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))
* Scenarios: [features/schedule.feature](features/schedule.feature), [features/rollback.feature](features/rollback.feature)
* Sources: README "Calendar and tables", [glossary](00-glossary.md) (Schedule, Late), operation `getSchedule`

| ID | Requirement |
| --- | --- |
| REQ-SCH-001 | Late (defined in the glossary): an entry is late when it has a planned date and either it is still `planned` and the date is before today (UTC), or it was released on a later UTC date than planned. |
| REQ-SCH-002 | `getSchedule` returns one entry per (service version, stage) whose planned date or actual time falls in `from` to `to`, both inclusive, across the tenant's active projects. Each entry carries project, service, version, stage, `releaseOfRecord`, state, planned date and actual time. Entries come from live events only. |
| REQ-SCH-003 | The schedule filters by project, service, stage and state, and sorts by date (default), service, project, stage or version, in pages. |
| REQ-SCH-004 | A range with `to` before `from`, or longer than 400 days, gets 422. |
| REQ-SCH-005 | The UI release calendar shows the schedule in a week view and a month view, with planned and actual dates told apart, late entries marked, and its filters kept in the URL. Each week is a row with its ISO week number. On a desktop window of at least 1280 x 720 the month fits on the page without scrolling; a day shows as many entries as fit and counts the rest. |
| REQ-SCH-006 | The UI table view shows the schedule with sorting and filtering on its columns. |
| REQ-SCH-007 | A calendar entry names the release train its service version is a member of (the first by name and a count, when there are several). |
| REQ-SCH-008 | The calendar shows each release train as a bar over its days, in every week it runs, with its dates and phase, and its milestones on their days. A week counts the trains that have no room. |
| REQ-SCH-009 | Opening a release train from the calendar shows a side panel with its dates, its status and stage progress (by the dashboard's rules) and its members. The open train is in the URL; a train the API does not know shows "Release train not found". |
| REQ-SCH-010 | The calendar filters by one release train and by one or more stages, both kept in the URL. |
| REQ-SCH-011 | The calendar exports the shown entries as CSV. Cells that a spreadsheet would read as a formula are neutralized. |
| REQ-SCH-012 | A calendar day with entries or milestones is marked and opens a dialog. It shows the day's sprints and milestones, and its entries as a tree of project, service and version with stage, state and release train. A version leads to its service version page. |
| REQ-SCH-014 | The release trains and milestones of an archived project are not part of `getTimeline`, so no calendar, dashboard or search shows them. |
| REQ-SCH-013 | Days, release trains, releases and milestones of the calendar can be selected by pointer and keyboard; the selected one is outlined. A context menu opens on them by right click, the context-menu key or Shift+F10, and by a click on an empty day. A `user` adds a release, a release train or a milestone; edits a release train or milestone; changes a release's date or state or marks it as released; adds a release to a release train or takes it out; and removes a release (its version is withdrawn), a release train (archived) or a milestone (deleted). Removing asks first. The checks, roles and reasons are those of the pages of these things. A `viewer` gets only the items that open something. |
| REQ-SCH-015 | A schedule entry of a rolled back version has `rolledBackAt` and keeps its date. Approved by the user, 2026-12-26. |
