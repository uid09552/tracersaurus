# Requirements: main dashboard (DSH)

* Status: Approved in the session
* Approver: max rgbg, in the session ("Approve the scenarios and build it"; REQ-DSH-009 to 012: "Approve the tree scenarios and build it"; REQ-DSH-013 to 027 and the use of Cytoscape: approved by the repo owner in the design session, as recorded in issue #161)
* Scenarios: [features/dashboard.feature](features/dashboard.feature)
* Sources: [DESIGN.md](../../DESIGN.md) (Dates, Roles, URL state, Empty states), [trains.md](trains.md) (REQ-TRN-006 members and stage status)

The main dashboard is the first page after login. It shows the service versions of one release train, where each one is in each stage, and the details of a selected version. The project and the train are chosen in the URL.

| ID | Requirement |
| --- | --- |
| REQ-DSH-001 | The dashboard shows each service version of the selected train in a row, with its version, and one bar per stage it has an actual or planned date in. Actual dates are shown as actual bars, planned dates as planned bars. |
| REQ-DSH-002 | Stages can be selected and deselected. Only the selected stages are shown in the timeline. The selection is in the URL as `stages`. |
| REQ-DSH-003 | Planned and actual dates are shown separately, each with the stage name. No date is shown without its stage. |
| REQ-DSH-004 | Selecting a row shows the details of that service version in a panel: service name, version and its stage status. The selected version is in the URL as `version`. |
| REQ-DSH-005 | A `viewer` sees no create control. A `user` sees the "New release" control. The server still enforces the role. |
| REQ-DSH-006 | A release train without services shows an empty state with the text "No services in this release train yet". |
| REQ-DSH-007 | A failed load shows the error state with the `traceId` from the problem response. |
| REQ-DSH-008 | A release train of another tenant is not shown: the API answers 404 and the page shows no release train data. |
| REQ-DSH-009 | Below the table, the dependency tree shows the direct dependencies of the selected service version, from `listDependencies`: service versions and packages, each with its origin (`manual` or `sbom`). |
| REQ-DSH-010 | A node with `hasChildren` expands one level at a time: a service version node by listing the dependencies of that version, a package node by listing them with `parentPackageId` of the root version. A node without dependencies has no expand control. |
| REQ-DSH-011 | A cycle ends the tree: a service version already on the path to the root is shown marked "already shown" and has no expand control. |
| REQ-DSH-012 | The tree area has its own states: no selection ("Select a service to see its dependencies"), no dependencies ("No dependencies"), and a failed load with the `traceId`. |
| REQ-DSH-013 | With no projects, the dashboard shows the empty state "No projects yet". A `user` gets the action "New project", which opens the project dialog of the Projects page. |
| REQ-DSH-014 | With no release trains in the project, the dashboard shows the empty state "No release trains yet". A `user` gets the action "New release train", a dialog for name, dates and description. The created train becomes the selected one and is in the URL. |
| REQ-DSH-015 | A train without services offers the action "Add service versions" to a `user`, which opens the train page. |
| REQ-DSH-016 | A `viewer` sees the empty states without actions, and the text "Ask a user of your tenant to create one". |
| REQ-DSH-017 | The release table is a tree. The rows are the train's service versions. Each of these rows has an expand control, and its dependencies are read only when it is expanded. Expanding shows the dependency service versions below it, indented, with their versions; a row without any then loses its control. A failed read is shown with its `traceId`, and the row keeps its control. A dependency row has an expand control if it has dependencies. Packages are not rows of the table. |
| REQ-DSH-018 | A dependency row shows its own stage bars, from its service version's stage status. |
| REQ-DSH-019 | Selecting a dependency row shows its details and puts its version in the URL, like any row. |
| REQ-DSH-020 | A service version already on the path to the root is shown marked "already shown" and does not expand again. |
| REQ-DSH-021 | The timeline has one column per ISO week from the week of the train's start to the week of its end, with week labels (the first day of the week as day-month, such as `07-12`; changed from the week number, and later from month-day, at the owner's request in the session), stage bands above the weeks for the selected stages, one bar per stage date in the week of that date (actual solid, planned outlined), and a marker for today. The table of stage dates stays available as the text alternative. |
| REQ-DSH-022 | The overview shows the train name and, per stage, whether it is done, skipped or expected on the latest planned date. Members that skipped a stage are not counted for it. The stage is done when every other member that has it has an actual date and is not rolled back, and skipped when every member that has it skipped it. |
| REQ-DSH-023 | Related releases list the project's other release trains with their dates. Choosing one selects it. |
| REQ-DSH-024 | A failed load of the train list shows the error state with the `traceId` in the overview, and the release table stays when the train is named in the URL. |
| REQ-DSH-025 | The dependency graph (Service view) shows the selected service version and the service versions it depends on, transitively, as nodes with directed edges; the selected one is marked. It is drawn with Cytoscape. |
| REQ-DSH-026 | The Component view adds package dependencies as nodes. The Service view has none. |
| REQ-DSH-027 | The graph code loads on demand, only once a service version is selected. The dependency tree is the text alternative of the graph. |
| REQ-DSH-028 | **Proposed, not yet approved.** The details panel shows an SBOM summary when the selected version has a current SBOM: its component count and a link to the version page. Without a current SBOM the summary is not shown. |
| REQ-DSH-029 | **Proposed, not yet approved.** A context menu opens on a row of the release table by right click, or by the context-menu key or Shift+F10 on a focused row. A `user` gets "Open version", "Edit service" and "Manage release train members"; a `viewer` gets "Open version" and "Open service". Each action opens the page that already holds the form (version, service or release train page). Escape closes the menu; the arrow keys move in it. |
| REQ-DSH-030 | **Proposed, not yet approved.** A context menu opens on the empty area of the dashboard. A `user` gets "New release train", "New release" (when a train is selected) and "New project"; a `viewer` gets no custom menu. |
| REQ-DSH-031 | **Proposed, not yet approved.** A context menu opens on the train name and on each related release of the overview: "Open release train" for everyone, and "Edit release train" for a `user`. |
| REQ-DSH-034 | **Proposed, not yet approved.** The release train drop-down is replaced by a panel that lists the project's release trains as bars on a day scale, with name, status (Archived, Released, Planned or On Track, derived from the dates) and a marker for today. Choosing a train opens it on the dashboard. |
| REQ-DSH-035 | **Proposed, not yet approved.** The panel has a date range: 2, 4 or 8 weeks from the Monday of the current week, or a custom range. Trains outside the range show no bar. |
| REQ-DSH-036 | **Proposed, not yet approved.** The panel can be hidden and shown again. The browser remembers the choice in its local storage; a hidden panel still names the selected train. |
| REQ-DSH-037 | In the train panel, member-derived stage spans run from the day after the previous span to the last date any member has for that stage (actual, else planned), the first from the train's start date. Milestone-derived spans take precedence as specified in REQ-DSH-043. A train without a visible stage span shows a plain train bar. |
| REQ-DSH-038 | **Proposed, not yet approved.** The browser remembers the shown release train per project in its local storage. A visit to the dashboard without a train in the URL preselects the remembered train when the project still has it, else the first train. A train in the URL wins. |
| REQ-DSH-039 | **Proposed, not yet approved.** While the train panel is hidden, a drop-down with the project's trains takes its place for choosing the train. |
| REQ-DSH-040 | The train panel shows milestones in the range as markers with their name and planned date. Member stage windows and markers come from the timeline; milestone-derived spans use the complete per-train milestone list. A stage span is "done" when it ends before today. Failures are identified as in REQ-DSH-045. |
| REQ-DSH-041 | **Proposed, not yet approved.** The date scale of the train panel has a band per month, a column per ISO week with its week number and date range (such as `14–20 Dec`), and marks today with its date. |
| REQ-DSH-042 | **Proposed, not yet approved.** A milestone in the train panel is a speech bubble with its date and name, in a lane above the train's bars, connected to a diamond at its date. Bubbles that would overlap are stacked. |
| REQ-DSH-043 | In the train panel, match active stage names literally, case-insensitively and at whole-name boundaries in each train milestone name. A matching stage spans the earliest through latest matching planned dates, inclusive, even when outside the train or displayed range. These dates take precedence over member dates. |
| REQ-DSH-044 | A milestone may match several stages; a single matching milestone gives a one-day span. Unmatched stages retain their member-derived spans. Stage names inside longer words or followed by underscore do not match. |
| REQ-DSH-045 | Overlapping stage spans remain separately visible with accessible full dates and source and a train-stage text table. Failed or loading sources are identified rather than treated as empty; retry and trace IDs are provided. Timeline truncation is disclosed, and stale project responses never appear in the current project. |
| REQ-DSH-046 | The release trains above and the services below start scrolled so that today is in view. While the days scroll horizontally, the train name and status, and the service and version columns, stay in place. A range without today starts at its beginning. |
| REQ-DSH-047 | The main view uses the whole width of the window next to the navigation. |
| REQ-DSH-033 | Each stage bar on the timeline shows its date (day-month): the actual date, else the planned one. |
| REQ-DSH-032 | **Proposed, not yet approved.** The overview names the train's status next to its name: "Released" when every stage is done or skipped, "Delayed" when a stage is still expected on a date before today, otherwise "On Track". |
