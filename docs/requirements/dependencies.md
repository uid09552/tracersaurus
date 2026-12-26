# Requirements: dependencies, drill-down and graph (DEP)

* Status: Proposed
* Approver: — (record name and date here on approval)
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))
* Scenarios: [features/dependencies.feature](features/dependencies.feature), [features/rollback.feature](features/rollback.feature)
* Sources: README "Dependencies", "Drill-down", "Tree view", "Graph search", [ADR 0001](../decisions/0001-domain-model.md) G2 and "Contents of a service version", [glossary](00-glossary.md) section 5, operations `addDependency`, `listDependencies`, `removeDependency`, `getDependencyGraph`

| ID | Requirement |
| --- | --- |
| REQ-DEP-010 | The `stageId` filter of `listServiceVersionDependents` returns only versions that are published to the stage (released and not rolled back). Approved by the user, 2026-12-26. |
| REQ-DEP-001 | "Contains" (defined in the glossary, section 5): direct through a manual dependency or a current-revision `sbom` dependency; transitive only through the package edges of the revision that listed each package, and through target service versions; cycles end; exact versions only. |
| REQ-DEP-002 | A `user` links a service version to a package by a purl with a version (201). Linking the same target again returns the existing link (200). A purl without a version, or one the normalization rejects, gets 422. |
| REQ-DEP-003 | A `user` links a service version to another service version of the tenant, in any project (201, idempotent). A target ID from another tenant gets 404. |
| REQ-DEP-004 | A `user` removes a manual dependency (204). An `sbom` dependency cannot be removed one by one (409). |
| REQ-DEP-005 | `listDependencies` returns the direct dependencies, manual and current-revision `sbom`, each with its origin and `hasChildren`. If both origins name the same target, both are listed. |
| REQ-DEP-006 | `getDependencyGraph` returns the nodes and edges reachable from a service version, cut at `depth` and `maxNodes`, with `truncated: true` when a cap cut it. |
| REQ-DEP-007 | Cross-product resolution: an SBOM package whose purl without version equals a registered service purl, and whose version is exactly a version string of that service, links to that service version and is traversed into it. A package that looks first-party but matches no service version is marked unresolved. |
| REQ-DEP-008 | The UI drill-down tree expands dependencies one level at a time (package nodes in the context of their SBOM revision); a dependency table and a graph view show the same data. |
