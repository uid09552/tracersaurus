# Requirements: schedule, calendar and table (SCH)

* Status: Proposed
* Approver: — (record name and date here on approval)
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))
* Scenarios: [features/schedule.feature](features/schedule.feature)
* Sources: README "Calendar and tables", [glossary](00-glossary.md) (Schedule, Late), operation `getSchedule`

| ID | Requirement |
| --- | --- |
| REQ-SCH-001 | Late (defined in the glossary): an entry is late when it has a planned date and either it is still `planned` and the date is before today (UTC), or it was released on a later UTC date than planned. |
| REQ-SCH-002 | `getSchedule` returns one entry per (service version, stage) whose planned date or actual time falls in `from` to `to`, both inclusive, across the tenant's active projects. Each entry carries project, service, version, stage, `releaseOfRecord`, state, planned date and actual time. Entries come from live events only. |
| REQ-SCH-003 | The schedule filters by project, service, stage and state, and sorts by date (default), service, project, stage or version, in pages. |
| REQ-SCH-004 | A range with `to` before `from`, or longer than 400 days, gets 422. |
| REQ-SCH-005 | The UI release calendar shows the schedule in a week view and a month view, with planned and actual dates told apart, late entries marked, and its filters kept in the URL. |
| REQ-SCH-006 | The UI table view shows the schedule with sorting and filtering on its columns. |
