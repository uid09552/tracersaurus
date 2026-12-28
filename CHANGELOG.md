# Changelog

All notable changes. Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Version 0.1.0 has not been released: no images or chart are published yet, so run from source ([compose.md](docs/guides/compose.md)).

## [Unreleased]

### Changed

* An archived project is read-only: every write below it (REST and MCP, removals included) gets 409 until the project is restored ([#258](https://github.com/uid09552/tracersaurus/issues/258)). Pipelines that still write into an archived project now fail.

### Added

* Multi-tenant REST API (`/api/v1`) with OIDC login, roles `user` and `viewer`, and API keys for pipelines. Tenant isolation by row-level security.
* Projects, services, versions, stages, stage events, release trains and milestones.
* `POST /api/v1/releases` (`registerRelease`, MCP `register_release`): a pipeline registers a service, its version, and a release or plan at a stage in one call. See [pipelines.md](docs/guides/pipelines.md).
* Rolling back a release: the stage event kind `rolledBack`, `rolledBackAt` on a stage status and a schedule entry; the staging board and the dependents filter by stage show only published versions. All pods must run this version before the first rollback ([helm.md](docs/guides/helm.md)).
* The staging board on a past date: `asOf` on `getStagingBoard` (MCP `get_staging_board`) shows what was published at a time, without planned versions, including what was archived since.
* Webhooks for releases ([ADR 0028](docs/decisions/0028-outbound-webhooks.md)): up to 5 per project, told about releases, rollbacks and corrections with a signed HTTPS POST (Standard Webhooks headers), retried, listed with their deliveries (MCP `list_webhooks`, `list_webhook_deliveries`). Off until the operator sets `webhook_allowed_hosts` and `webhook_signing_key` for service and worker (Helm `webhooks.*`); migrate before updating the pods.
* SBOM upload (CycloneDX, SPDX), background parsing, package search and dependency graph, reverse lookup of dependents.
* MCP endpoint `/mcp` with a tool contract (`api/mcp-tools.json`), see [mcp.md](docs/guides/mcp.md).
* Per-tenant quotas.
* Angular UI with Siemens iX: dashboard, projects, versions, trains, staging board, package search, SBOM and "Used by" panels.
* Docker images, Compose stack, Helm chart, APISIX gateway.
* Operations: restore test, alert rules, performance test.
* Guides in [docs/guides/](docs/guides/): user guide, pipelines, operations, configuration, authentication.

### Changed (breaking)

* The gateway runs the browser login ([ADR 0020](docs/decisions/0020-gateway-oidc-login.md)): a confidential OIDC client with the authorization code grant and PKCE, the code exchanged by the gateway, the session in an encrypted `HttpOnly` cookie, the access token forwarded to the backend. The UI holds no token and no longer uses `oidc-client-ts`; session writes need the header `X-Tracersaurus-CSRF: 1`.
* Upgrade: create a session Secret (`oidc.sessionSecret.existingSecret`, Compose `OIDC_SESSION_SECRET`); turn the identity provider's public UI client into the confidential gateway client with the redirect addresses `<origin>/auth/callback` and `<origin>/signed-out` (Keycloak realm: client `tracersaurus`, `tracersaurus-ui` removed; Auth0: Regular Web Application); set `oidc.clientId` where it differs from the audience; remove `oidc.uiClientId` and the frontend's `TRACERSAURUS_OIDC_*` variables (now ignored).

### Known limitations

* Security scans (ZAP, image scan) have not run; see [SECURITY.md](SECURITY.md).
* The frontend bundle exceeds its 1 MB budget.
* No backup job is shipped; see [operations.md](docs/guides/operations.md).
