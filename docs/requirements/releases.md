# Requirements: releases overview and dependency graph (REL)

* Status: Accepted
* Approver: the user, 2026-12-28
* Scenarios: [features/releases.feature](features/releases.feature)
* Sources: [design](../designs/releases-overview.md) (rules, tags as links, UI), [glossary](00-glossary.md) (Release status, Upstream / downstream release), operations `listReleases` and `getRelease`, MCP tools `list_releases` and `get_release`

A release is a service version. The rules for status and link state are those of the design.

| ID | Requirement |
| --- | --- |
| REQ-REL-001 | `listReleases` returns one entry per service version that has a schedule entry (REQ-SCH-002) in the range, with all its active stages, its tags and its next planned stage. It filters by project, stage, status and text, sorts by date or service name, in pages. Archived versions are left out. Wrong ranges and more than 5,000 releases get 422; a cursor with other filters gets 400. Approved by the user, 2026-12-28. |
| REQ-REL-002 | The status of a release is `overdue`, `released` or `open` by the rules of the design. `counts` covers all matches before the status filter. Approved by the user, 2026-12-28. |
| REQ-REL-003 | The link between a release and one it depends on directly is `ready`, `waiting` or `atRisk` by the rules of the design. A release with a risky upstream link is at risk. Approved by the user, 2026-12-28. |
| REQ-REL-004 | `getRelease` returns the release with its direct upstream and downstream releases, each with origin and link state, at most 100 a side, and says when a side was cut. Approved by the user, 2026-12-28. |
| REQ-REL-005 | The Releases page has the tabs Releases, Dependency graph and Stage dates, kept in the URL. Addresses from before the tabs show the table they were made for. Approved by the user, 2026-12-28. |
| REQ-REL-006 | The Releases tab shows the counts, the filters and one row per release with version, service, project, next date, stages, dependencies, status and tags. Filters and the open release are in the URL. The service name links to the service and the version links to the version. Approved by the user, 2026-12-28; the links 2026-12-29. |
| REQ-REL-011 | **Proposed, not yet approved.** A row of the Releases table has a menu, opened by right click on the row or by its "Actions" button. A right click on a link keeps the browser's own menu. Everyone gets "Open version", "Show dependencies", "Copy link to version" and "Open service". A `user` also gets, for the version: "Plan or release a stage", "Edit version tags" and "Withdraw version"; for the service: "New release of this service", "Edit service tags", "Edit service description" and "Archive service". Withdrawing and archiving ask first, keep the history and offer an Undo while the page is open. The checks, roles and reasons are those of the pages of these things. Requested by the user, 2026-12-29. |
| REQ-REL-007 | A tag whose value is an `http` or `https` address is a link that shows its host and opens in a new tab; any other tag is text. Approved by the user, 2026-12-28. |
| REQ-REL-008 | The side panel shows the upstream and downstream releases of the open release with their state, and leads to the graph. Approved by the user, 2026-12-28. |
| REQ-REL-009 | The Dependency graph tab shows the chosen release between its upstream and downstream releases, with the state and origin of each link, zoom, fit and full screen, and a table with the same links. Choosing a card shows that release; Back returns. Approved by the user, 2026-12-28. |
| REQ-REL-010 | The MCP tools `list_releases` and `get_release` give the same answers as the REST operations. Over both, a release of another tenant is not found, and no answer names a service version of another tenant. Approved by the user, 2026-12-28. |
