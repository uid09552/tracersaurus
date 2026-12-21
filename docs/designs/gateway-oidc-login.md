# OIDC login at the gateway (backend code exchange)

* **Status:** Approved by the owner on 2026-12-21 (in the implementing session), after the Goldfish review
  ([report](gateway-oidc-login.md.review.md)). Approval covers ADR 0020, the requirements REQ-AUTH-020 to 028 with their
  scenarios, the change to [security.md](../guardrails/security.md) A07, removing `oidc-client-ts` from
  `frontend/package.json`, removing the frontend's own OIDC specs, and the breaking Helm and Compose settings below.
* **Supersedes in part:** [ADR 0013](../decisions/0013-gateway.md) (the gateway gains a session; B1 stays), the
  browser login of T1.10 and the OIDC keys of `config.json` (T1.17).
* **Model:** TestModeller (`gateway/apisix.yaml` there): APISIX `openid-connect` in session mode, the browser holds only
  a cookie, the gateway forwards the access token as `Authorization: Bearer` to the backend.

## Problem

The Angular UI was a public OIDC client: it ran the authorization code flow with PKCE in the browser
(`oidc-client-ts`), kept the access token in JavaScript memory and sent it to `/api`. Any XSS could take the token,
the public client could not authenticate itself at the token endpoint, and the UI needed the identity provider's
origin in its CSP and in `config.json`.

## Goals

1. The gateway is the OIDC client: a **confidential client** (client id and secret), the **authorization code grant**
   with PKCE and nonce, the **code exchanged by the gateway** in the back channel, never in the browser.
2. The browser gets an encrypted `__Host-tracersaurus` cookie (`HttpOnly`, `Secure`, `SameSite=Lax`) and nothing else.
3. The gateway **forwards the access token** in `Authorization: Bearer` on every `/api` request of a browser session and
   renews it with the refresh token before it expires.
4. The backend does not change and still validates every JWT (ADR 0003, ADR 0013 B1).
5. Other callers are unchanged: `X-API-Key`, and callers with their own bearer JWT on `/api` and `/mcp`.

## Non-goals

No change to `api/openapi.yaml`, the backend, roles, tenancy or the database. No server-side session store. `/mcp`
gets no session access. Dev mode (`make dev`) is unchanged: no gateway, no login, no token.

## How it works

```text
browser ──cookie──▶ APISIX ──Authorization: Bearer <access token>──▶ backend (validates the JWT as before)
          ▲           │ ▲
          │ 302       │ │ code + client secret + PKCE verifier (back channel)
          └── IdP ◀───┘ └── access, ID and refresh token, kept in the encrypted session cookie
```

1. A page without a session (frontend route, `unauth_action: auth`) is answered 302 to the IdP with
   `response_type=code`, the client id, `state`, `nonce`, an S256 `code_challenge` and (Auth0) `audience`.
2. The IdP returns to `https://<host>/auth/callback`. APISIX checks `state`, exchanges the code with the client secret
   and the verifier, validates the ID token, stores the tokens in the cookie and redirects to the page first asked for.
3. `/api/...` with the cookie: the session route renews the access token when it is within 30 seconds of expiry and sets
   `Authorization: Bearer` towards the backend. The cookie itself is removed towards the backend.
4. An ended session (idle 30 minutes, rolling 1 hour without renewal, absolute 8 hours, or a failed refresh) gets
   **401** on `/api`. The UI reloads at most once a minute, which runs step 1.
5. `/logout` clears the session, revokes the tokens at the IdP and redirects to its end-session endpoint with
   `post_logout_redirect_uri=https://<host>/signed-out`.

## Gateway routes

Highest priority first. `backend-common` stays on every backend route; it now also removes `Cookie` and allows the
`X-Tracersaurus-CSRF` header in CORS. The Helm copy of `apisix.yaml` keeps its own http handling (no `scheme` vars).

| Priority | Route | Matches | Does |
| --- | --- | --- | --- |
| 30 | `operational-endpoints` | `/healthz`, `/readyz`, `/metrics` | 404 (unchanged) |
| 25 | `ui-public` | `/signed-out`, `/config.json`, `/favicon.ico`, `/licenses/*`, the content-hashed build files | frontend, no login: these hold no data |
| 20 | `api-with-key` | `X-API-Key` present | unchanged |
| 15 | `api-with-token` | `Authorization` present on `/api/*`, or any `/mcp` | bearer pre-check, unchanged (client id = audience) |
| 13 | `api-session-read` | `GET`, `HEAD`, `OPTIONS` on `/api/*` | session, `unauth_action: deny`, token forwarded |
| 12 | `api-session-write` | other methods on `/api/*` with `X-Tracersaurus-CSRF: 1` and `Origin` absent or `UI_ORIGIN` | the same |
| 11 | `api-csrf-denied` | any other `/api/*` request | 403 problem, never reaches the backend |
| 0 | `frontend` | `/*` | session, `unauth_action: auth`, nothing forwarded; owns `/auth/callback` and `/logout` |

Session settings (all session routes; `set_access_token_header` and `access_token_in_authorization_header` only on the API ones):

```yaml
openid-connect:
  discovery: "${{OIDC_DISCOVERY_URL}}"
  client_id: "${{OIDC_CLIENT_ID}}"
  client_secret: "${{OIDC_CLIENT_SECRET}}"
  bearer_only: false
  use_pkce: true
  use_nonce: true
  accept_unsupported_alg: false
  scope: "${{OIDC_SCOPE}}"
  authorization_params: { audience: "${{OIDC_AUDIENCE}}" }
  redirect_uri: "${{OIDC_REDIRECT_URI}}"
  logout_path: /logout
  post_logout_redirect_uri: "${{OIDC_POST_LOGOUT_REDIRECT_URI}}"
  revoke_tokens_on_logout: true
  renew_access_token_on_expiry: true
  access_token_expires_leeway: 30
  ssl_verify: true
  timeout: 3
  unauth_action: deny            # auth on the frontend route
  set_access_token_header: true  # API routes only
  access_token_in_authorization_header: true
  set_id_token_header: false
  set_userinfo_header: false
  set_refresh_token_header: false
  session:
    secret: "${{OIDC_SESSION_SECRET}}"
    cookie_name: __Host-tracersaurus
    cookie_secure: true
    cookie_http_only: true
    cookie_same_site: Lax
    idling_timeout: 1800
    rolling_timeout: 3600
    absolute_timeout: 28800
```

### CSRF

1. `SameSite=Lax`: a cross-site `POST` does not carry the cookie.
2. A write reaches `api-session-write` only with `X-Tracersaurus-CSRF: 1` and an `Origin` that is absent or `UI_ORIGIN`.
   Another site cannot add the header without a CORS preflight, which is answered only for `UI_ORIGIN`.
3. Anything else falls to `api-csrf-denied`: 403 `application/problem+json`, type
   `https://tracersaurus.dev/problems/csrf`. The body is static, so its trace id is in the `X-Request-Id` response
   header instead of the body (accepted deviation from api-guidelines; the openapi already lists 403 for writes).

`GET /logout` from another site can sign a user out. Accepted: low impact, no data exposed.

### Refresh tokens and replicas

The cookie is the only session state, so every gateway replica must use the same `OIDC_SESSION_SECRET`; rotating it
signs everyone out. Parallel requests near expiry may refresh twice with the same refresh token, so refresh-token
rotation with reuse detection must not revoke on the second use: Keycloak's "Revoke refresh token" stays off
(explicit in the realm); for Auth0 turn rotation off for this application or set a reuse interval of at least 60 seconds.

## Identity providers

* **Keycloak realm:** client `tracersaurus` becomes the confidential gateway client: standard flow on, PKCE S256,
  redirect URIs `…/auth/callback`, post-logout URIs `…/signed-out`, default client scope `tracersaurus`. The public
  client `tracersaurus-ui` is removed.
* **Auth0:** a *Regular Web Application* replaces the *Single Page Application*: callback `https://<host>/auth/callback`,
  logout URL `https://<host>/signed-out`, RP-initiated logout on (for `end_session_endpoint`), `offline_access` in
  `OIDC_SCOPE`, `OIDC_AUDIENCE` the API identifier, rotation as above. Its client id is not the audience, so set `OIDC_CLIENT_ID`.

## Frontend

* `AuthService` keeps its name and holds no token: `signOut()` navigates to `/logout`, `reauthenticate()` reloads on a
  401 at most once a minute. `auth.settings.ts`, `return-url.ts` (and their specs) and `oidc-client-ts` go.
* `makeClient` sends `X-Tracersaurus-CSRF: 1` on every request and calls `reauthenticate()` on a 401; the
  hand-written upload and download in `sboms-api.ts` do the same.
* The `auth/callback` route goes. `/signed-out` stays an SPA page; the app does not call `/me` there.
* Sign out: in dev mode (`me().devMode`) navigate to `/signed-out` as before, otherwise `signOut()`.
* `config.json` holds `apiBasePath` only (unknown keys are ignored); the entrypoint loses the OIDC variables and the
  CSP origin; `connect-src 'self'`.

## Configuration (breaking)

| Compose env / Helm value | |
| --- | --- |
| `OIDC_CLIENT_ID` / `oidc.clientId` | New; default the audience |
| `OIDC_CLIENT_SECRET` / `oidc.clientSecret` | Exists; now also used for the code exchange |
| `OIDC_SESSION_SECRET` / `oidc.sessionSecret.existingSecret`, `.key` | New, required, at least 32 characters |
| `OIDC_REDIRECT_URI`, `OIDC_POST_LOGOUT_REDIRECT_URI` | New; from `ui.origin`: `<origin>/auth/callback`, `<origin>/signed-out` |
| `OIDC_SCOPE` / `oidc.scope` | New; default `openid profile` |
| `oidc.uiClientId`, `TRACERSAURUS_OIDC_*` of the frontend | Removed |

Upgrade: create the session Secret, change the IdP client (above), set the new values, then `helm upgrade`.

## Requirements (added to `docs/requirements/auth.md` and `features/auth.feature`)

| ID | Requirement |
| --- | --- |
| REQ-AUTH-020 | A browser signs in through the gateway with the authorization code grant; the gateway exchanges the code with its client secret and PKCE. |
| REQ-AUTH-021 | The browser holds only an `HttpOnly`, `Secure`, `SameSite=Lax` session cookie; no token reaches the page. |
| REQ-AUTH-022 | The gateway forwards the session's access token to the backend as `Authorization: Bearer` and renews it before it expires; it does not forward the cookie. |
| REQ-AUTH-023 | A session write without the CSRF header, or from another origin, gets 403 at the gateway. The UI sends the header on every API request. |
| REQ-AUTH-024 | `/api` without a valid session gets 401; a page without a session redirects to the identity provider; the UI reloads on a 401 at most once a minute. |
| REQ-AUTH-025 | Sign out ends the gateway session and the IdP session and shows the signed-out page, which needs no session. |
| REQ-AUTH-026 | A request that brings its own `Authorization` or `X-API-Key` is never handled as a session. |
| REQ-AUTH-027 | A session made on one gateway replica works on every replica. |
| REQ-AUTH-028 | Parallel requests while the access token is renewed all succeed. |

The scenarios are in `docs/requirements/features/auth.feature`.

## Security (security.md)

| Item | Answer |
| --- | --- |
| Tenant isolation | Unchanged; the tenant comes from the validated token at the backend. No new table or endpoint. |
| JWT | Backend validates every forwarded token as before. The gateway validates the ID token (signature, `iss`, `aud`, `nonce`, unsupported algorithms rejected). |
| A01 | The return path after login is the original request URI kept by the gateway; no return-URL parameter. Session routes never match a request with its own credentials. |
| A02 | Client and session secret from Secrets, never the ConfigMap; cookie encrypted (lua-resty-session v4, AES-256-GCM). |
| A04/A05 | CSRF as above. CORS `allow_credential` stays false (same origin). |
| A07 | **Changed** to: authorization code with PKCE at the gateway as a confidential client; the browser holds a session cookie, never a token. |
| A09 | The cookie never reaches the backend logs; tokens are never logged. |
| XSS | Can still call the API while the page is open, but can no longer take a token away. The strict CSP stays. |

## Alternatives considered

* **Keep the SPA public client.** Rejected: the token is in JavaScript.
* **Backend-for-frontend in the Rust service.** Rejected: new crates, a session store and a trust boundary in the
  backend; the gateway does it with configuration only.
* **Redis session storage.** Deferred until tokens do not fit in a cookie.
* **Only SameSite for CSRF.** Rejected: the header check is cheap and stateless.
* **Public SPA with its own login redirect.** Rejected: brings back a return-URL parameter.

## Verification

* `deploy/apisix/test/run.sh` with `stub-idp.py`: the full code flow with a cookie jar, PKCE and secret checked by the
  stub, the token forwarded, the cookie not forwarded, renewal and parallel renewal, CSRF 403, logout, public paths,
  bearer and key routes unchanged, a session from one gateway accepted by a second.
* `deploy/keycloak/test/run.sh` and `deploy/compose/test.sh`: sign-in against the real realm through the gateway.
* Frontend unit specs (CSRF header, 401 reload throttle, sign out, no `/me` on `/signed-out`), Playwright e2e.
* `deploy/helm/test.sh` and `kind-test.sh`: new values, public path 200, `/` 302 to the IdP. ZAP scans the public pages.
