# ADR 0020: OIDC login at the gateway

* Status: Accepted
* Date: 2026-12-21
* Approver: repository owner (approved in the implementing session, after the Goldfish review)
* Design: [docs/designs/gateway-oidc-login.md](../designs/gateway-oidc-login.md), review [gateway-oidc-login.md.review.md](../designs/gateway-oidc-login.md.review.md)
* Amends: [ADR 0013](0013-gateway.md) (identity at the gateway), the browser login of T1.10

## Context

The UI was a public OIDC client (authorization code with PKCE in the browser, `oidc-client-ts`). The access token
lived in JavaScript, where any XSS can take it, and the public client could not authenticate at the token endpoint.

## Options

**Who runs the login**
* **A1. The gateway (APISIX `openid-connect`) as a confidential client**, code exchanged in the back channel, session in a cookie, access token forwarded to the backend.
* **A2. A backend-for-frontend in the Rust service.** New crates, a session store and a trust boundary in the backend.
* **A3. Keep the SPA public client.**

**Session storage**
* **B1. Encrypted cookie** (lua-resty-session v4), stateless, shared secret across replicas.
* **B2. Redis.** Smaller cookie and server-side revocation, one more stateful service.

## Decision

**A1 and B1**, as in the design.

* Session routes only for `/api/*` and the UI; they never match a request with its own `Authorization` or `X-API-Key`.
  `/mcp` keeps bearer and key only.
* The gateway forwards the access token as `Authorization: Bearer`; the backend validates it as every other token
  (ADR 0013 B1 stays: no identity headers, the backend decides).
* CSRF: `SameSite=Lax`, plus the header `X-Tracersaurus-CSRF: 1` and an `Origin` check on writes; otherwise 403 at the gateway.
* Cookie `__Host-tracersaurus`, `Secure`, `HttpOnly`; idle 30 minutes, rolling 1 hour, absolute 8 hours.
* Refresh-token rotation must tolerate a repeated refresh (Keycloak "Revoke refresh token" off; Auth0 rotation off or a reuse interval).

## Consequences

* **Security.** No token in the browser. A07 in security.md is changed to match. The gateway now holds a session secret (a Secret, never the ConfigMap); rotating it signs everyone out.
* **Operations.** Breaking settings: new `OIDC_SESSION_SECRET`, `OIDC_CLIENT_ID`, redirect URIs; the UI client of the identity provider becomes a confidential web client; the frontend's OIDC settings go.
* **Follow-ups.** Redis storage if a provider's tokens do not fit in a cookie.
