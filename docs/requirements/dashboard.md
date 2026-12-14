# Requirements: main dashboard (DSH)

* Status: Approved in the session
* Approver: max rgbg, in the session ("Approve the scenarios and build it"; REQ-DSH-009 to 012: "Approve the tree scenarios and build it")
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
