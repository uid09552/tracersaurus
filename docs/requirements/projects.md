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
| REQ-PROJ-005 | A `user` renames, relabels or archives a project (200). An archived project keeps all its data, is left out of `listProjects`, and can still be read with `getProject`. Projects are never deleted. |
| REQ-PROJ-006 | `listProjects` finds projects by case-insensitive name substring (`q`), by exact name (`name`) and by labels (all given labels must match), sorted by `name` by default, in pages with `nextCursor`. |
| REQ-PROJ-007 | The UI project list searches by name, filters by label chips, and opens create and edit dialogs; write controls are hidden from a `viewer`. |
| REQ-PROJ-008 | On the project list, Open and a double-click on a project's non-interactive row area open the dashboard for that project. Row actions remain independently operable. Open, Stages and services, and Edit are compact icon buttons with accessible names and tooltips; Edit is hidden from a `viewer`. A keyboard user can open the same dashboard using Open. |
