# Auth0 configuration for a non-production Compose stack

* **Status:** Draft; not approved or implemented. Since [ADR 0020](../decisions/0020-gateway-oidc-login.md)
  the gateway runs the browser login: read the SPA client settings below as the gateway's
  *Regular Web Application* (`OIDC_CLIENT_ID`, client secret, `OIDC_SESSION_SECRET`), see
  [the Auth0 guide](../guides/oidc-auth0.md).
* **Scope:** An isolated, single-host test deployment using Auth0 and a
  containerized PostgreSQL database. This is not a production deployment.
* **Operator choices:** Host-managed secret files; an existing HTTPS reverse
  proxy of unspecified location; no backup or recovery. Replace Keycloak with
  Auth0 in the main Compose stack; keep the separate dev-mode stack unchanged.
  These choices do not approve the design or a deployment.
* **Related:** [local Compose guide](../guides/compose.md),
  [Auth0 guide](../guides/oidc-auth0.md),
  [security guardrails](../guardrails/security.md).

## Problem

The existing Compose stack is explicitly local-only and hard-codes Keycloak
and its issuer. An `.env` file containing Auth0 settings would currently be
ignored. It also uses one example database credential, a self-signed
certificate, and local-only network assumptions. Do not copy it unchanged and
call it an Auth0 or production deployment.

## Goals and non-goals

* Change the main Compose configuration to Auth0 and remove its Keycloak
  service and local-realm bootstrap. Provide a checked-in `.env.example`
  containing all of its operator-settable, non-secret values and references to
  separately managed secret files.
* Use Auth0's authorization-code flow with PKCE and the existing roles and
  tenant claims. Do not add a dev-mode bypass.
* Keep the separate dev-mode stack unchanged. Update the main stack's helper,
  documentation and tests to reflect removal of local Keycloak.
* Do not claim production readiness, resilience, backups or recovery. Use only
  disposable test data. The absence of a tested backup and recovery plan
  prevents production use under the project guardrails.
* No new API, data model, UI component or schema migration. Authentication
  configuration and deployment behavior change and need approval.

## Proposed operator settings

These are illustrative proposed inputs, not settings accepted by today's Compose file.
The [Compose example](../../deploy/compose/.env.example) marks them as
unimplemented until the implementation and secret interfaces are agreed.
Values are examples, not real domains or credentials.

```dotenv
UI_ORIGIN=https://tracersaurus.example.org
OIDC_ISSUER=https://example.eu.auth0.com/
OIDC_DISCOVERY_URL=https://example.eu.auth0.com/.well-known/openid-configuration
OIDC_AUDIENCE=https://api.tracersaurus.example.org
OIDC_UI_CLIENT_ID=replace-with-public-spa-client-id
OIDC_TENANT_CLAIM=https://tracersaurus.example.org/tenant
OIDC_ROLE_CLAIM=https://tracersaurus.example.org/roles
BACKEND_IMAGE=example.invalid/tracersaurus-backend@sha256:REPLACE_WITH_DIGEST
FRONTEND_IMAGE=example.invalid/tracersaurus-ui@sha256:REPLACE_WITH_DIGEST
POSTGRES_IMAGE=example.invalid/postgres@sha256:REPLACE_WITH_DIGEST
DB_NAME=tracersaurus
DB_APP_URL_FILE=/absolute/path/to/app-database-url
DB_WORKER_URL_FILE=/absolute/path/to/worker-database-url
DB_MIGRATION_URL_FILE=/absolute/path/to/migration-database-url
GATEWAY_OIDC_SECRET_FILE=/absolute/path/to/gateway-oidc-secret
```

The final example must enumerate every actual interpolation input, including
gateway image, host bindings, certificate and trust-bundle references once
their design is settled. No passwords, tokens, private keys or PEM contents go
in `.env.example` or `.env`. `.env` is already ignored by git. Paths do not
make the contents safe by themselves: ownership, permissions and the delivery
mechanism must be checked.

The backend issuer must match Auth0's `iss`, including its trailing slash;
the discovery URL has no double slash. The UI authority is the issuer without
the trailing slash, and its client ID is the public SPA client ID, not the
audience. The backend's tenant and role claim names are the two namespaced
claims configured in the Auth0 Action. The gateway and backend validate the
same issuer and audience. Auth0 integration has not been tested live.

The proposed names are Compose inputs, not current application settings:
Compose must map them to the backend's `TRACERSAURUS_OIDC_ISSUER`,
`TRACERSAURUS_OIDC_AUDIENCE`, `TRACERSAURUS_TENANT_CLAIM` and
`TRACERSAURUS_ROLE_CLAIM`, the UI's `TRACERSAURUS_OIDC_AUTHORITY`,
`TRACERSAURUS_OIDC_CLIENT_ID` and `TRACERSAURUS_OIDC_AUDIENCE`, and the
gateway's `OIDC_ISSUER`, `OIDC_DISCOVERY_URL` and `OIDC_AUDIENCE`. The proposed
`*_FILE` settings have no current implementation; their exact use depends on the
approved secret-delivery design.

## Boundaries and unresolved blockers

1. **TLS:** [security.md](../guardrails/security.md) requires TLS everywhere,
   including PostgreSQL. The current APISIX upstreams are HTTP and the
   database setup does not establish a verified TLS configuration. Determine,
   implement and test authenticated TLS for proxy-to-gateway,
   gateway-to-backend, gateway-to-frontend and each database client before the
   stack is used. Identify the proxy's location, certificate issuers, trust
   stores, endpoint names, rotation and failure behavior. Never substitute
   `ssl_verify: false` or a plaintext network.
2. **Secret delivery:** The backend currently accepts its database URL through
   configuration or an environment variable, while APISIX reads its TLS and
   OIDC secrets from environment variables. Host-managed files cannot be
   passed securely merely by naming paths in `.env`. Choose and approve a
   secret-delivery design that complies with the guardrails; test exposure in
   container configuration, logs and process arguments. Any new secrets or
   trust-boundary design needs an approved ADR before implementation.
3. **Database roles:** Provision separate non-superuser application and worker
   logins and a migration-only owner, with the existing required worker
   membership and row-level security. Define initial provisioning without
   leaking credentials. Test `FORCE ROW LEVEL SECURITY`, non-owner/no
   `BYPASSRLS` access and cross-tenant denial. Do not use the example
   superuser for application traffic.
4. **Proxy:** Its location, certificate management, forwarding headers and
   access restrictions are not yet known. Document and test a trusted proxy
   boundary and prevent direct public access to the gateway's internal port.
5. **Operations:** No backups or recovery were requested. Clearly mark the
   configuration unsuitable for production; decide whether it can be used
   safely for disposable testing once items 1–4 are resolved.

## Data, API and identity

No new tables, schema changes, REST or MCP operations, or OpenAPI diff.
Existing shared-schema tenant isolation and transaction-local tenant context
remain authoritative. The tenant comes from the verified token or API-key
owner, never a proxy header. The gateway strips identity headers, prechecks
JWTs and the backend validates them again. Roles stay `user` and `viewer`.

Auth0 setup follows the existing guide: an administrator-controlled
`app_metadata.tenant`, mapped roles, namespaced claims, asymmetric signatures,
an audience-specific access token and an allowed callback and web origin.
Neither user-editable metadata nor a client-supplied tenant header is trusted.
Configure the SPA callback as `<UI_ORIGIN>/auth/callback`, logout redirect as
`<UI_ORIGIN>/signed-out`, and allowed web origin as `UI_ORIGIN`. After a
successful migration, an operator creates each test tenant using the existing
`tenant create` CLI with the application database role; a failed command is
reported and never silently ignored. The Auth0 tenant claim must match an
existing tenant name.

The tenant claim must be one string; missing, unknown or differently typed
claims are rejected. The role claim may be a string or array; unknown roles are
ignored, no recognized role is forbidden, and `user` wins over `viewer` when
both are present. These are existing semantics, not new roles.

## Proposed deployment requirements and scenarios

These are draft requirements for review, not approved requirements. Existing
authentication behavior is covered by `REQ-AUTH-001` through `REQ-AUTH-009`
and tenant-isolation requirements; their existing status and approval still
need confirmation. No canonical requirement or scenario is changed here.

* **REQ-DEPLOY-001:** The main Compose stack reads the agreed Auth0 settings
  and does not start Keycloak.
* **REQ-DEPLOY-002:** Required secret files and authenticated TLS must be
  correctly configured; failures never fall back to plaintext or grant access.
* **REQ-DEPLOY-003:** A reverse proxy cannot grant or alter identity with
  forged headers, and database roles preserve tenant isolation.
* **REQ-DEPLOY-004:** Local dev-mode Compose behavior is unchanged.

```gherkin
@REQ-DEPLOY-001
Scenario: Authenticate using the configured identity provider
  Given the stack is configured for a test OIDC issuer and audience
  When a caller authenticates through the UI
  Then the UI and gateway use the configured issuer and audience
  And the main stack does not start Keycloak

@REQ-DEPLOY-002
Scenario: Refuse unsafe secret or TLS configuration
  Given a required secret file is missing or a peer certificate is untrusted
  When the affected service starts or connects
  Then it fails without exposing a secret or accepting a plaintext connection

@REQ-DEPLOY-003
Scenario: Reject cross-tenant access through the proxy
  Given tenants "acme" and "other" have separate data
  When an "acme" caller sends forged tenant headers through the proxy
  Then the caller cannot access data belonging to "other"

@REQ-DEPLOY-004
Scenario: Preserve the separate local development stack
  Given the development Compose stack is selected
  When it is started for local use
  Then its existing development-mode behavior is unchanged
```

## Security review checklist

| OWASP 2025 | Design response |
| --- | --- |
| A01 access control | Preserve backend authorization, RLS, proxy header stripping and cross-tenant tests. |
| A02 misconfiguration | No dev mode or production label; explicit required values, loopback or restricted binding, safe startup failure. |
| A03 supply chain | Pin images by digest and scan them; additions require dependency review. |
| A04 cryptography | Verified TLS and secret delivery are blockers above. No secrets in env files or source. |
| A05 injection | Validate configuration and mount paths; no shell interpolation of untrusted values. |
| A06 insecure design | Least-privilege database roles and a tested proxy boundary are blockers. |
| A07 authentication | PKCE, verified issuer/audience/JWKS and existing tenant/role checks; test failure cases. |
| A08 integrity | Preserve migrations, RLS and image pinning; no backup/restore guarantee. |
| A09 logging | Do not log secrets or tokens; check startup and failure logs. |
| A10 exceptional conditions | Missing or invalid settings, credentials or trust fail closed. |

## Alternatives

* A commented Auth0 section in the existing local `.env.example` is misleading:
  Compose hard-codes the values and the settings would not take effect.
* Keeping Keycloak in the main stack was rejected by the operator. Replace its
  end-to-end coverage with mock-OIDC coverage; keep dev-mode Compose separate.
* A managed database or a vault would change the selected test topology; those
  remain options for a future production design.

## Verification and implementation order

Configuration and Compose files are exempt from TDD, but security and
application changes are not. First agree and approve any required ADR and
specific behavioral scenarios; never edit the API or requirement files
without separate approval. Then:

1. Add failing tests for new secret-reading and transport behavior, including
   missing secrets, incorrect certificate authorities and hostnames, redaction,
   least-privilege roles and tenant isolation. Run them red before code.
2. Implement the approved TLS and secret interfaces, then make tests green.
3. Update the main Compose file, its complete `.env.example`, helper and guide.
   Validate Compose rendering without exposing real secrets; lint and scan
   configuration, and verify the example matches all consumed variables.
4. Exercise a disposable database and mock OIDC provider end to end: valid
   login and roles; bad issuer, audience, tenant, role and signature; no token;
   proxy-header forgery; cross-tenant denial; and encrypted connections.
   Do not rely on a live Auth0 account in CI.
5. Check the separate dev-mode stack is unchanged and run
   `make verify`. A live Auth0 smoke test is optional and requires an operator's
   own account; never claim it ran without evidence.

Goldfish review and human approval are still required. This document does not
authorize implementation or an ADR.
