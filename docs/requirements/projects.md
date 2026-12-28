# Requirements: projects, labels and search (PROJ)

* Status: Approved
* Approver: uid09552, 2026-12-13
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))
* Scenarios: [features/projects.feature](features/projects.feature)
* Sources: README "Tenants, projects and search", [glossary](00-glossary.md) (Project, Label, Stage, Archived), operations `listProjects`, `createProject`, `getProject`, `updateProject`

| ID | Requirement |
| --- | --- |
| REQ-PROJ-001 | A `user` creates a project with a name, optional description and labels (201). Without stages it gets `dev`, `qa`, `prod` in that order, and `prod` is the release-of-record stage. |
| REQ-PROJ-002 | With stages given at creation, the project gets them in that order and the last is the release-of-record stage. |
| REQ-PROJ-003 | Project names are unique per tenant: a second project with the same name in the same tenant gets 409. The same name in another tenant is allowed. |
| REQ-PROJ-004 | Invalid input gets 422 with the invalid fields in `errors`: a label outside the label rule, more than 20 labels, more than 20 stages, duplicate stage names, an unknown field. |
| REQ-PROJ-005 | A `user` renames, relabels or archives a project (200). An archived project keeps all its data, is left out of `listProjects`, and can still be read with `getProject`. |
| REQ-PROJ-011 | An archived project is read-only: every write below it (stages, services, stage rules, versions, releases, stage events, dependencies, SBOMs, release trains, members, milestones, sprint schedule, webhooks), removals included, gets 409 over REST and MCP and changes nothing until the project is restored. `updateProject` and `deleteProject` stay possible; package tags belong to the tenant and are not affected. Approved by the user, 2026-12-28. |
| REQ-PROJ-009 | A `user` permanently deletes an archived project with `deleteProject` and `If-Match` (204): its stages, services, versions, stage events, release trains, sprint schedule, dependencies and SBOMs are gone. A project that is not archived, or whose versions another project depends on, gets 409 and stays. A `viewer` gets 403. It cannot be undone (ADR 0022). |
| REQ-PROJ-010 | `listProjects` with `archived=true` returns only archived projects. The UI project list has a "Show archived" switch; there a `user` restores a project or deletes it permanently after typing its name. |
| REQ-PROJ-006 | `listProjects` finds projects by case-insensitive name substring (`q`), by exact name (`name`) and by labels (all given labels must match), sorted by `name` by default, in pages with `nextCursor`. |
| REQ-PROJ-007 | The UI project list searches by name, filters by label chips, and opens create and edit dialogs; write controls are hidden from a `viewer`. |
| REQ-PROJ-008 | On the project list, Open and a double-click on a project's non-interactive row area open the dashboard for that project. Row actions remain independently operable. Open, Stages and services, and Edit are compact icon buttons with accessible names and tooltips; Edit is hidden from a `viewer`. A keyboard user can open the same dashboard using Open. |
