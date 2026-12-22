# Project sprint schedules

Status: approved in the sprint design session. Design:
[project-sprints.md](../designs/project-sprints.md).
Scenarios: [sprints.feature](features/sprints.feature).

* **REQ-SPR-001:** A user can create a bounded, numbered project sprint
  schedule from a start date, whole-week cycle and number of calendar months.
  A viewer can read but not create it.
* **REQ-SPR-002:** A user can extend a schedule, including after expiry. A
  clipped final sprint resumes its original cycle and earlier labels stay.
* **REQ-SPR-003:** A user can adjust the cycle from a scheduled natural sprint
  boundary strictly after today. Earlier labels stay and numbering continues.
* **REQ-SPR-004:** Schedule writes require the current ETag and are isolated by
  tenant over both REST and MCP.
* **REQ-SPR-005:** Both dashboard timelines show the sprints intersecting a
  displayed week, including their date ranges and accessible text.
* **REQ-SPR-006:** The release-schedule table uses each item's own project
  schedule for each displayed date. The release calendar shows the sprints of
  the projects in it as colored bands above each week; projects with the same
  sprints share a band. Missing labels and failed loads are distinguished.
* **REQ-SPR-007:** MCP enforces the same role, validation, ETag and schedule
  behavior as REST.
* **REQ-SPR-008:** An adjustment preview confirms affected horizons; conflicts
  preserve unsaved intent and failed schedule reads can be retried.
* **REQ-SPR-009:** Archived projects, invalid fields, arithmetic overflow and
  segment limits are rejected without changing the schedule. Calendar-month
  arithmetic clamps to the last day of the destination month.
