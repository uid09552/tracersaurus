# Requirements: packages and dependents (PKG, PURL)

* Status: Proposed
* Approver: — (record name and date here on approval)
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))
* Scenarios: [features/packages.feature](features/packages.feature), [features/rollback.feature](features/rollback.feature)
* Sources: README "Graph search", "Tags", [ADR 0001](../decisions/0001-domain-model.md) E1, [glossary](00-glossary.md) section 4, operations `searchPackages`, `getPackage`, `updatePackageTags`, `listPackageDependents`

REQ-PKG-003 follows ADR 0001 (direct by default); the draft contract still defaults `transitive` to `true` (T0.6a item 13).

REQ-PURL-001 and REQ-PURL-002 are defined in the [glossary](00-glossary.md#4-purl-normalization-and-package-identity) with their case tables, which are the unit-test oracle (T6.1).

| ID | Requirement |
| --- | --- |
| REQ-PURL-001 | Purl normalization (glossary): purls are normalized when stored, with the three documented deviations; rejected purls are never repaired. |
| REQ-PURL-002 | Package key (glossary): the normalized purl without qualifiers, or `nopurl:<type>/<name>@<version>` for an SBOM component without a usable purl. |
| REQ-PKG-001 | `searchPackages` finds the tenant's packages by exact normalized purl (with or without version), name or namespace substring, type, exact version and tags. |
| REQ-PKG-002 | `getPackage` shows the purl parts, declared licenses (shown, not evaluated), tags and `dependentCount`, the number of service versions that contain it directly. |
| REQ-PKG-003 | `listPackageDependents` lists the service versions that contain a package, each with project, release time and stage statuses, direct by default; with `transitive=true` also transitive dependents with a shortest `path`. It filters by project and by stage released to. |
| REQ-PKG-010 | The `stageId` filter of `listPackageDependents` returns only versions that are published to the stage (released and not rolled back). Approved by the user, 2026-12-26. |
| REQ-PKG-011 | With `asOf` and `stageId`, `listPackageDependents` lists the versions that contain the package and were published to the stage at that time, by the events as corrected today, using the current dependencies. `asOf` without `stageId` gets 422. Approved by the user, 2026-12-31. |
| REQ-PKG-012 | The package page filters its dependents by a past date (the end of that day, UTC), keeps it in the URL as `asOf`, and says that current dependencies are used. Approved by the user, 2026-12-31. |
| REQ-PKG-004 | A `user` sets tags on a package, such as a license file or source link (200); tag rules as in REQ-SVC-004. |
| REQ-PKG-005 | The UI search page answers "which services contain X": search a package, open its detail, and see its dependents and tags. |
| REQ-PKG-006 | The UI search page has the tabs "Search" (the package search) and "Explore". Explore covers the release trains of the last 3 (default), 6 or 12 months; tab and time range are in the URL. |
| REQ-PKG-007 | Explore shows a graph of those releases, their services with version, the stages a service is planned for or released to, and its sub-services. Components (packages) appear when a service is opened, their sub-components when a component is opened. The same nodes and connections are available as a table. |
| REQ-PKG-008 | Selecting a release in Explore grays out everything except the release, its services, their stages and their dependencies. Selecting a stage grays out everything except the stage, the services planned for or released to it, their releases and their dependencies. Closing the selection removes the graying. |
| REQ-PKG-009 | A selected node's details are shown to the left of the graph, with dates as DD-MM-YYYY: for a release its start, end, description and milestones; for a service its releases and each stage with its planned or released date; for a stage its services with their date in that stage. |
