# Gateway

Task T1.18 ([#34](https://github.com/uid09552/tracersaurus/issues/34)), [ADR 0013](../decisions/0013-gateway.md); browser login [ADR 0020](../decisions/0020-gateway-oidc-login.md). Apache APISIX in standalone mode (no etcd, no Admin API) in front of the UI and the backend. Files: `deploy/apisix/config.yaml` (startup) and `deploy/apisix/apisix.yaml` (routes).

## What it does

| Path | Goes to | Checks at the gateway |
| --- | --- | --- |
| `/api/*`, `/mcp` with an `X-API-Key` header | backend | rate limit per key. The backend validates the key. |
| `/api/*` with an `Authorization` header, and every `/mcp` request | backend | bearer token pre-check (issuer, audience, signature through the JWKS, expiry); no token or a bad one is 401, a token for another audience 403. |
| `/api/*` otherwise (a browser) | backend | the browser session: no session is 401; the gateway adds the session's access token as `Authorization: Bearer`. A write (not `GET`, `HEAD`, `OPTIONS`) also needs `X-Tracersaurus-CSRF: 1` and an `Origin` that is `UI_ORIGIN` or absent, else 403 (problem type `…/problems/csrf`) without reaching the backend. |
| `/healthz`, `/readyz`, `/metrics` | nowhere | 404. |
| `/signed-out`, `/config.json`, `/favicon.ico`, `/licenses/*`, the content-hashed build files | frontend | none: they hold no data. |
| everything else, including `/auth/callback` and `/logout` | frontend | the browser login: without a session, a redirect to the identity provider. Rate limit per client address. |

## Browser login (ADR 0020)

The gateway is the OIDC client of the UI: a **confidential client** (`OIDC_CLIENT_ID`, `OIDC_CLIENT_SECRET`) with the authorization code grant, PKCE (S256) and a nonce. The identity provider returns the code to `/auth/callback`; the gateway exchanges it in the back channel, checks the ID token, and keeps the access, ID and refresh tokens in an encrypted cookie `__Host-tracersaurus` (`HttpOnly`, `Secure`, `SameSite=Lax`). The browser never sees a token. On `/api` the gateway forwards the access token, renews it 30 seconds before it expires, and removes the cookie before the request reaches the backend. A session ends after 30 minutes idle, 1 hour without renewal or 8 hours at most; then `/api` answers 401 and the UI reloads, which starts a new login. `/logout` clears the session, revokes the tokens and sends the browser to the identity provider's end-session endpoint, which returns to `/signed-out`.

A request that brings its own `Authorization` or `X-API-Key` is never a session. `/mcp` has no session at all.

Every replica must have the same `OIDC_SESSION_SECRET`: the cookie is the only session state, so any replica can read it. Changing the secret signs everyone out. Parallel requests near expiry can use the same refresh token twice, so the identity provider must allow that (Keycloak: "Revoke refresh token" off, the default; Auth0: see [its guide](oidc-auth0.md)).

`GET /logout` from another site can sign a user out; this is accepted (no data is exposed).

On backend routes it also sets a request id (`X-Request-Id`), allows CORS only for `UI_ORIGIN`, limits bodies to 1 MiB (the backend's limit), sets security headers and timeouts, and **removes** incoming identity headers (`X-User-*`, `X-Tenant*`, `X-Forwarded-User`, `X-Userinfo`, token headers). Plain HTTP (port 9080) only redirects to HTTPS (port 9443). Prometheus metrics are on port 9091.

**The backend decides.** The pre-check rejects bad tokens early; the backend validates every token and key again and ignores identity headers. A viewer's write is refused by the backend (403), because the gateway does not know roles.

## Compression (#268)

The gateway compresses with gzip the JSON answers of a listed set of `GET` paths (lists, the dependency graph, the schedule and similar) from 1 KiB, when the client sends `Accept-Encoding: gzip`. The list is the `gzip` plugin's filter in `apisix.yaml`. Callers that reach the backend directly get no compression.

Two rules decide what is on the list:

* **No secret next to chosen text (BREACH).** The answers that show a new API key or webhook secret are `POST`s, and only `GET` is compressed. Login routes and `/mcp` are not on the list.
* **No `ETag`.** Compressing turns a strong `ETag` into a weak one (`W/"…"`), which `If-Match` refuses, so every later edit would fail. Single resources with an `ETag` stay uncompressed.

A new `GET` endpoint stays uncompressed until it is added. Add it only if both rules hold.

## Settings (environment, no secrets in files)

`BACKEND_ADDR`, `FRONTEND_ADDR`, `UI_ORIGIN`, `OIDC_ISSUER`, `OIDC_DISCOVERY_URL` (the issuer without a trailing slash plus `/.well-known/openid-configuration`; the chart derives it) and `OIDC_AUDIENCE` (the same values as the backend's `oidc_issuer` and `oidc_audience`; the audience is also the client id of the bearer pre-check), `OIDC_CLIENT_SECRET`, `TLS_SNI`, `TLS_CERT` and `TLS_KEY` (PEM contents). For the browser login: `OIDC_CLIENT_ID` (the confidential client; the chart defaults it to the audience), `OIDC_SCOPE` (`openid profile`; Auth0 adds `offline_access`), `OIDC_REDIRECT_URI` (`<UI origin>/auth/callback`), `OIDC_POST_LOGOUT_REDIRECT_URI` (`<UI origin>/signed-out`; the chart derives both) and `OIDC_SESSION_SECRET` (at least 32 random characters). In Kubernetes the secrets (`OIDC_CLIENT_SECRET`, `OIDC_SESSION_SECRET`, `TLS_KEY`) come from Secrets. APISIX reads environment variables when it starts; a changed variable needs a restart.

Routes are re-read every second when the file changes; the file must end with `#END`. Mount the Kubernetes ConfigMap as a directory, not as a single file (see the APISIX docs on standalone mode).

Behind a load balancer the client address is the balancer's, unless `nginx_config.http.real_ip_from` is set for it in `config.yaml`.

## Checks

* `deploy/apisix/lint.sh` (run by `make verify`): the file ends with `#END`, no secret in a file, no wildcard CORS, `ssl_verify` on, bearer-only with `unauth_action: deny`, identity headers removed, HTTPS redirect, no Admin API; for the browser login a `Secure`, `HttpOnly`, `SameSite` cookie named `__Host-…`, PKCE, no unsupported ID token algorithms, the CSRF check, the cookie removed towards the backend, no token headers to the upstream. `lint.test.sh` shows each rule fails on a broken copy.
* `make docker-test-gateway` (CI: `.github/workflows/gateway.yml`): starts the image with these files in front of stub backend, frontend and identity provider (`test/stub-idp.py`, a real authorization code flow that checks the client secret and the PKCE verifier) and checks the browser login (redirect with PKCE, nonce and audience, code exchange, cookie attributes, no token to the browser, token but no cookie to the backend, own credentials win over the session, CSRF 403, parallel requests during renewal, the session on a restarted gateway, logout) and: no token, a bad token, an expired one, a wrong audience or issuer, another key and `alg: none` are rejected; a valid token and an API key reach the backend; large JSON lists are compressed, while secrets, `/mcp` and resources with an `ETag` are not; forged identity headers do not; `/healthz`, `/readyz` and `/metrics` are 404; headers, CORS, body limit, rate limit, metrics, no Admin API and no configuration errors in the log. It needs Docker, openssl, curl and python3 and uses ports 9080, 9443, 9091 and 18080 to 18082.

Not covered here: a viewer's write (403) needs the backend and a write operation (T2.1); the end-to-end role test runs against the [local stack](compose.md) (T1.20).
