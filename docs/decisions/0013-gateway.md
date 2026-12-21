# ADR 0013: Apache APISIX gateway

* Status: Accepted; amended by [ADR 0020](0020-gateway-oidc-login.md) (the gateway also runs the browser login and forwards the session's token; B1 stays)
* Date: 2026-12-12
* Approver: uid09552 (A1 and B1, T1.18 session)
* Task: T0.7 (l), [#12](https://github.com/uid09552/tracersaurus/issues/12)

## Context

[ARCHITECTURE.md](../../ARCHITECTURE.md) section 6 places Apache APISIX in front of the UI and the backend: TLS, routing (`/` to the UI, `/api` and `/mcp` to the backend), rate limits, security headers and a JWT pre-check. The gateway is a new trust boundary (T1.18), so where identity is decided must be explicit.

## Options

**Deployment**
* **A1. APISIX standalone with a declarative `apisix.yaml`** (no etcd), mounted from a ConfigMap; the same file serves Docker Compose.
* **A2. APISIX Ingress Controller** with CRDs. Kubernetes-native, but needs etcd or the controller's own store, and does not run in Compose.
* **A3. A plain Kubernetes ingress (NGINX).** Simpler, but no JWT pre-check or per-key rate limits.

**Identity**
* **B1. The gateway pre-validates JWTs; the backend always validates again and never trusts identity headers from the gateway.**
* **B2. The gateway validates and passes identity headers; the backend trusts them.** One validation, but any path that bypasses the gateway is open (ADR 0003, A2).

## Recommendation

**A1 and B1.**

* Routes: `/` to the frontend; `/api/**` and `/mcp` to the backend. `/healthz` and `/readyz` are not routed publicly.
* Plugins: `request-id` (propagated as `X-Request-Id`), `cors` limited to the configured UI origin, `limit-req` per client address and per key `id`, `response-rewrite` for security headers (HSTS, CSP from DESIGN, `X-Content-Type-Options`, `Referrer-Policy`), request size limits, and `openid-connect` in bearer-only mode (or `jwt-auth` with the JWKS) as a pre-check.
* Requests with `X-API-Key` skip the JWT pre-check and go to the backend, which validates the key.
* The gateway strips any incoming `X-User-*`, `X-Tenant*` and `X-Forwarded-User` headers. The backend ignores identity headers regardless.
* Network policy: the backend accepts traffic only from the gateway (and the worker from nothing).
* The admin API is disabled in standalone mode; secrets (TLS keys, OIDC client secret) come from Kubernetes Secrets, never from the ConfigMap.

## Decision

**A1 and B1** as recommended. Details settled while building T1.18:

* A token that is valid but meant for another audience gets 403 from the pre-check (the plugin's answer); every other bad token gets 401. The backend answers 401 in both cases when it is reached.
* The gateway's client id is the backend's `oidc_audience`, and the pre-check requires the audience to match it, so both check the same audience.
* A viewer's write is refused by the backend (403), not by the gateway: the gateway does not know roles and must not.
* TLS terminates on 9443; port 9080 only redirects. Metrics are served on port 9091, never on a public route.
* Rate limits (20 requests per second with a burst of 40) apply per API key on the key route and per client address on the token route.

## Consequences

* **Security.** Defense in depth: a gateway misconfiguration cannot grant access, because the backend re-validates. A02: no admin API exposed.
* **Operations.** One declarative file for Compose and Helm; config changes are a rollout, not a live API call.
* **Rollout.** T1.18, then T1.14, T1.19, T1.20.
