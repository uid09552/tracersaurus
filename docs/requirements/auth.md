# Requirements: authentication and roles (AUTH)

* Status: Proposed
* Approver: — (record name and date here on approval)
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))
* Scenarios: [features/auth.feature](features/auth.feature)
* Sources: README "Access control", [ADR 0003](../decisions/0003-authentication-and-roles.md), [auth design](../designs/auth-rbac-mcp.md) sections 3 and 4

Terms as in the [glossary](00-glossary.md).

| ID | Requirement |
| --- | --- |
| REQ-AUTH-001 | A request with a valid JWT (issuer, audience, expiry, not-before, signature, key ID) is authenticated; `GET /me` returns the subject, display name, tenant, role and `authMethod: jwt`. |
| REQ-AUTH-002 | A request with an invalid JWT gets 401: expired, wrong audience, wrong issuer, unknown `kid`, `alg: none`, a shared-secret algorithm, or a bad signature. A request without credentials gets 401. |
| REQ-AUTH-003 | A valid JWT whose tenant claim is missing or names no tenant gets 403. |
| REQ-AUTH-004 | A valid JWT whose role claim is missing or holds no known role gets 403. If it holds both `viewer` and `user`, the role is `user`. |
| REQ-AUTH-005 | Every operation allows exactly the roles in its `x-roles`: a `viewer` gets 403 on every write operation and succeeds on every read operation. |
| REQ-AUTH-006 | The first request of a `(tenant, subject)` pair creates a user record with the display name from the token; later requests reuse it. |
| REQ-AUTH-007 | A token must carry `exp`, and `exp - iat` must not exceed the maximum token lifetime (default 1 hour, configurable); otherwise 401. A clock difference of up to 60 seconds is tolerated for `exp` and `nbf`. |
| REQ-AUTH-008 | Signing keys come from the configured issuer's key set (JWKS) over HTTPS with a timeout. A token with an unknown `kid` makes the server refresh the key set, at most once a minute. If the key set cannot be fetched, cached keys are used for at most one hour; after that every request with a token fails with 503, never with access. |
| REQ-AUTH-009 | The tenant claim and the role claim are read from the configured claim names, which may be dotted paths into nested claims (`realm_access.roles`). The tenant claim must be a single string; anything else gets 403. The role claim may be a string or an array of strings; values that name no role are ignored. |
| REQ-AUTH-010 | The user record is keyed on `(tenant, issuer, subject)`. Concurrent first requests create one record. Every request with a token updates the record's display name (the subject when the token has none), role and the time the role was seen. |
| REQ-AUTH-011 | If the tenant lookup or the database fails, the request fails with 503 (or 401 where no identity was established); it never proceeds without a checked tenant and role. |

## Browser login at the gateway

Approved by the owner on 2026-12-21. Design: [gateway-oidc-login.md](../designs/gateway-oidc-login.md), [ADR 0020](../decisions/0020-gateway-oidc-login.md).
These run at the gateway (APISIX); the backend still validates every token as above.

| ID | Requirement |
| --- | --- |
| REQ-AUTH-020 | A browser signs in through the gateway with the authorization code grant; the gateway is a confidential client and exchanges the code with its client secret and a PKCE verifier. |
| REQ-AUTH-021 | The browser holds only an `HttpOnly`, `Secure`, `SameSite=Lax` session cookie; no token reaches the page. |
| REQ-AUTH-022 | The gateway forwards the session's access token to the backend as `Authorization: Bearer` and renews it before it expires; it does not forward the session cookie. |
| REQ-AUTH-023 | A session request that writes (not `GET`, `HEAD` or `OPTIONS`) without the header `X-Tracersaurus-CSRF: 1`, or from another origin than the UI's, gets 403 at the gateway and never reaches the backend. The UI sends the header on every API request. |
| REQ-AUTH-024 | `/api` without a valid session gets 401; a page without a session redirects to the identity provider; the UI reloads the page on a 401 at most once a minute. |
| REQ-AUTH-025 | Sign out ends the gateway session and the identity provider's session and shows the signed-out page, which needs no session. |
| REQ-AUTH-026 | A request that brings its own `Authorization` or `X-API-Key` header is never handled as a session. |
| REQ-AUTH-027 | A session made on one gateway replica works on every replica that shares the session secret. |
| REQ-AUTH-028 | Parallel requests of one session while its access token is renewed all succeed. |
