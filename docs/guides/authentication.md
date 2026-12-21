# Authentication and roles

Task T1.5; design: [auth-rbac-mcp.md](../designs/auth-rbac-mcp.md) sections 3 and 4.

Every route under `/api/v1` needs a caller. `/healthz`, `/readyz` and the metrics listener do not.

## Configuration

`oidc_issuer`, `oidc_audience`, `oidc_mcp_audience` (an optional second audience for `/mcp`; the gateway pre-validates tokens against `OIDC_AUDIENCE` for both routes, so with a separate MCP audience the gateway's `/mcp` check must be changed by hand, see [gateway.md](gateway.md)), `tenant_claim`, `role_claim`, `token_max_lifetime_secs`, `jwks_url` (see [configuration.md](configuration.md)). Without `oidc_issuer` and outside dev mode every request to `/api/v1` is 401. The key set is fetched over HTTPS and the certificate is always verified against the system trust store ([ADR 0017](../decisions/0017-https-for-identity-provider-keys.md)); plain `http://` works only for loopback. The image needs CA certificates.

## The browser login

People sign in at the gateway, not in the UI ([ADR 0020](../decisions/0020-gateway-oidc-login.md), [gateway.md](gateway.md#browser-login-adr-0020)): the gateway runs the authorization code flow as a confidential client, keeps the session in an `HttpOnly` cookie and forwards the session's access token to the backend as `Authorization: Bearer`. For the backend it is a token like any other and everything below applies.

## What a token must be

* Sent as `Authorization: Bearer <token>`. `X-API-Key` together with `Authorization` is 400; API keys go in `X-API-Key` only, a key in `Authorization: Bearer` is 401.
* Signed with an asymmetric algorithm by a key in the issuer's key set; the token's `kid` must match, and the key's own `alg` (if the key set names one) must match the token. `alg: none` and shared secrets are rejected.
* `iss` and `aud` as configured; `exp` and `iat` present, `exp - iat` at most `token_max_lifetime_secs`; `nbf` and `exp` with 60 seconds of tolerance. Times are checked against the service's own clock.
* The key set is cached. An unknown `kid` refreshes it at most once a minute. If it cannot be fetched, cached keys serve for at most an hour; after that every token gets 503.

## Status codes

| Status | Meaning |
| --- | --- |
| 401 | No valid token (missing, malformed, expired, wrong audience or issuer, unknown `kid`, bad signature, lifetime too long). |
| 403 | A valid token but no access: tenant claim missing, not one valid string, unknown tenant or `demo` outside dev mode; no known role; or the operation's roles exclude the caller's role. |
| 503 | The check could not be made (key set or database unavailable). Never access. |

## Tenant, role and user

The tenant claim (default `tenant`) must equal a tenant name ([tenant provisioning](tenants.md)). The role claim (default `roles`) is a string or an array; values other than `viewer` and `user` are ignored; `user` wins over `viewer`. Both names may be dotted paths (`realm_access.roles`). Every request with a token creates or updates the user record `(tenant, issuer, subject)`: display name (the subject when the token has no `name`), role and the time the role was seen.

## Roles per operation

Routes are added only with their roles (`Secured::route`), so there is no route without a role check. `GET /api/v1/me` allows both roles. Authentication runs first (401, 403, 503), then the role check (403).

## Logs

The request log names the tenant and user ids, never headers, so tokens are not logged (a test starts the real binary, sends valid and invalid tokens and searches the output).

## Not built yet

* The generated role matrix from `x-roles` in `api/openapi.yaml` and the build failure for an operation without `x-roles`: needs a YAML reader (a dependency decision) and the routes of later tasks.
* API keys, the optional provider role mapping (the application layer supports it; there is no configuration key yet).
