# Requirements

* Status: Proposed
* Approver: — (record name and date here on approval; it covers every file listed below)
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))

What Tracersaurus does for users and API clients, as identified requirements (`REQ-<AREA>-NNN`) with Given/When/Then scenarios in [features/](features/). Terms are those of the [glossary](00-glossary.md). Requirements change only with a person's approval (guardrail G2); a scenario is never edited to make code pass.

**Rules.** Every requirement has at least one scenario tagged with its ID, and every scenario carries at least one known ID. Scenarios tagged `@ui` run in a browser (Playwright); the others run against the real application and a disposable database (`cucumber`), per [ADR 0014](../decisions/0014-test-first-tooling.md). The traceability check in T0.11 enforces both rules. Where ADR 0001 and the draft contract disagree, the requirement follows the ADR and names the T0.6a item that fixes the contract.

## Areas

| Area | Requirements | Scenarios |
| --- | --- | --- |
| AUTH | [auth.md](auth.md) | [auth.feature](features/auth.feature) |
| TEN | [tenants.md](tenants.md) | [tenants.feature](features/tenants.feature) |
| PROJ | [projects.md](projects.md) | [projects.feature](features/projects.feature) |
| STAGE | [stages.md](stages.md) | [stages.feature](features/stages.feature) |
| SVC | [services.md](services.md) | [services.feature](features/services.feature) |
| VER | [versions.md](versions.md), case tables in the [glossary](00-glossary.md#3-version-identity-ordering-and-latest-version) | [versions.feature](features/versions.feature) |
| EVT, BOARD | [stage-events.md](stage-events.md) | [stage-events.feature](features/stage-events.feature), [staging-board.feature](features/staging-board.feature), [as-of-board.feature](features/as-of-board.feature), [as-of-board-ui.feature](features/as-of-board-ui.feature) |
| SCH | [schedule.md](schedule.md) | [schedule.feature](features/schedule.feature) |
| SPR | [sprints.md](sprints.md) | [sprints.feature](features/sprints.feature) |
| KEY | [api-keys.md](api-keys.md) | [api-keys.feature](features/api-keys.feature) |
| AUD | [audit.md](audit.md) | [audit.feature](features/audit.feature) |
| DEP | [dependencies.md](dependencies.md) | [dependencies.feature](features/dependencies.feature) |
| SBOM | [sboms.md](sboms.md) | [sboms.feature](features/sboms.feature) |
| PKG, PURL | [packages.md](packages.md), case tables in the [glossary](00-glossary.md#4-purl-normalization-and-package-identity) | [packages.feature](features/packages.feature) |
| MCP | [mcp.md](mcp.md) | [mcp.feature](features/mcp.feature) |
| DEV | [dev-mode.md](dev-mode.md) | [dev-mode.feature](features/dev-mode.feature) |
| NAV | [navigation.md](navigation.md) | [navigation.feature](features/navigation.feature) |
| SCOPE | [scope.md](scope.md) | [scope.feature](features/scope.feature) |
| DOC | [api-docs.md](api-docs.md) | [api-docs.feature](features/api-docs.feature) |
| WHK | [webhooks.md](webhooks.md) | [webhooks.feature](features/webhooks.feature), [webhooks-delivery.feature](features/webhooks-delivery.feature), [webhooks-ui.feature](features/webhooks-ui.feature) |
| REL | [releases.md](releases.md) | [releases.feature](features/releases.feature) |

## Traceability: README feature to requirements

Every bullet under "Planned features" and "What it is not" in the [README](../../README.md).

| README feature | Requirements |
| --- | --- |
| Multi-tenant | REQ-TEN-001 to REQ-TEN-005, REQ-AUTH-001, REQ-AUTH-003 |
| Projects (with labels) | REQ-PROJ-001 to REQ-PROJ-005 |
| Search (projects by name or label) | REQ-PROJ-006, REQ-PROJ-007 |
| Services | REQ-SVC-001 to REQ-SVC-004 |
| Dependencies (with sub-dependencies, forming a graph) | REQ-DEP-001 to REQ-DEP-005 |
| Service versions | REQ-VER-001 to REQ-VER-006 |
| Drill-down | REQ-DEP-005, REQ-DEP-006, REQ-DEP-008 |
| Tree view | REQ-DEP-008 |
| Graph search ("which services contain package X") | REQ-PKG-001, REQ-PKG-003, REQ-PKG-005, REQ-DEP-007 |
| Tags (services, versions; dependencies see contract gap 18) | REQ-SVC-004, REQ-VER-004, REQ-PKG-004 |
| Release notes | REQ-VER-004, REQ-VER-007 |
| SBOM per service version | REQ-SBOM-001 to REQ-SBOM-008, REQ-PURL-001, REQ-PURL-002 |
| Stages per project | REQ-STAGE-001 to REQ-STAGE-007, REQ-PROJ-001, REQ-PROJ-002 |
| Stage rules per service | REQ-SVC-005, REQ-SVC-006, REQ-EVT-003 |
| Staging view | REQ-BOARD-001 to REQ-BOARD-007 |
| Release calendar (planned and actual, week and month) | REQ-SCH-001, REQ-SCH-002, REQ-SCH-005 |
| Release trains, milestones, Gantt-like timeline | REQ-TRN-001 to REQ-TRN-016 |
| Table view (sort and filter) | REQ-SCH-003, REQ-SCH-004, REQ-SCH-006 |
| REST API (read everything, write from pipelines) | REQ-AUTH-005, REQ-EVT-001 to REQ-EVT-010 |
| API keys for pipelines | REQ-KEY-004, REQ-EVT-007, REQ-EVT-008 |
| API keys per person | REQ-KEY-001 to REQ-KEY-008 |
| MCP server | REQ-MCP-001 to REQ-MCP-006 |
| Two roles | REQ-AUTH-004, REQ-AUTH-005, REQ-KEY-004 |
| Dev mode | REQ-DEV-001 to REQ-DEV-014 |
| Release history is append-only (design in brief) | REQ-EVT-005, REQ-EVT-010 |
| Not a vulnerability scanner | REQ-SCOPE-001 |
| Not a work tracker | REQ-SCOPE-002 |
| Not a deployment tool | REQ-SCOPE-003 |

"Releases link to features and bugs in your existing trackers" (README "The idea", item 4) has no requirement: work-item links are under "Later or not yet confirmed" in [tasks.md](../../tasks.md) and need a decision first.
