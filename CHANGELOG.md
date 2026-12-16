# Changelog

All notable changes. Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Version 0.1.0 has not been released: no images or chart are published yet, so run from source ([compose.md](docs/guides/compose.md)).

## [Unreleased]

### Added

* Multi-tenant REST API (`/api/v1`) with OIDC login, roles `user` and `viewer`, and API keys for pipelines. Tenant isolation by row-level security.
* Projects, services, versions, stages, stage events, release trains and milestones.
* SBOM upload (CycloneDX, SPDX), background parsing, package search and dependency graph, reverse lookup of dependents.
* MCP endpoint `/mcp` with a tool contract (`api/mcp-tools.json`), see [mcp.md](docs/guides/mcp.md).
* Per-tenant quotas.
* Angular UI with Siemens iX: dashboard, projects, versions, trains, staging board, package search, SBOM and "Used by" panels.
* Docker images, Compose stack, Helm chart, APISIX gateway.
* Operations: restore test, alert rules, performance test.
* Guides in [docs/guides/](docs/guides/): user guide, pipelines, operations, configuration, authentication.

### Known limitations

* Security scans (ZAP, image scan) have not run; see [SECURITY.md](SECURITY.md).
* The frontend bundle exceeds its 1 MB budget.
* No backup job is shipped; see [operations.md](docs/guides/operations.md).
