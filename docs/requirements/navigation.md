# Requirements: app navigation (NAV)

* **Status:** Approved.
* **Approver:** uid09552, 2026-12-18.
* **Task:** Navigation consolidation.
* **Scenarios:** [features/navigation.feature](features/navigation.feature)
* **Sources:** [DESIGN.md](../../DESIGN.md), [navigation design](../designs/navigation-consolidation.md)

| ID | Requirement |
| --- | --- |
| REQ-NAV-001 | The app shell groups Projects and Services under Workspace and Releases and Calendar under Release Management, while Dashboard and Search remain direct sidebar links. Selecting a nested link navigates to its existing route and indicates the active child and category. Categories support keyboard activation; Escape closes a collapsed category dropdown and restores focus to its category. Existing URLs and page-level navigation remain unchanged. |
| REQ-NAV-003 | The side navigation is closed until the reader opens it. The browser remembers whether it was left open or closed, also after a reload. |
| REQ-NAV-004 | The boxes of the dashboard, the service view and the version view can be moved and resized with mouse or keyboard. The browser remembers each view's layout; a box that is not shown right now keeps its place. |
| REQ-NAV-005 | A caller who may write can open a guided tour from the dashboard and the global search. It goes through project, stages, services, sprints, release train, version and first release, marks what is already there, opens the page of a step and highlights what to use there. It changes nothing itself and stays open across pages and reloads until closed. |
| REQ-NAV-007 | An address the app does not know shows "Page not found", one sentence and a link to the dashboard, and the address stays as typed. (Approved by uid09552 on 2026-12-28.) |
| REQ-NAV-006 | Holding the product name in the top navigation opens the game Release Snake in a dialog; a short click still leads to the dashboard. The browser remembers each user's best score. The game reads and changes no data of the service. |
| REQ-NAV-002 | Every page of a signed-in caller has a global search, opened from the top navigation or with Ctrl+K or ⌘K, except while another dialog is open. It finds menu entries, commands, projects, services, service versions and release trains of the tenant, archived ones left out. Every word of the query must occur in the entry's name or description; the best match comes first, versions of a service newest first. A tab per kind shows how many match; all results show at most 5 per kind, a tab at most 50. Choosing an entry opens its page or runs the command. Commands: New project, New service and New release train (in the selected project) for callers with the `user` role; Show late releases, Explore dependencies and Log out for everyone. The first match is chosen at the start, the arrow keys choose another, Enter opens it, the right arrow completes the name and Escape closes the search. Data is read only when the search is used; when it cannot be read, the menu entries and commands still work and the caller can retry. Limits: release trains are found from 200 days back to 199 days ahead; a version is found through its service's name (the newest 50 versions of up to 5 matching services) or, by version text alone, when it has a date in that range. (Requested by uid09552, 2026-12-22; the wording is approved with its pull request.) |
