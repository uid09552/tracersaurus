# Goldfish review: gateway-oidc-login.md

Three fresh-context reviewers (security and architecture, codebase details, implementation readiness), 2026-12-21.
Findings merged and ranked. "Resolved" says what changed in the design; "rejected" says why not.

## Blockers

1. **Stripping the client's `Authorization` with `proxy-rewrite` would delete the gateway's token.** `openid-connect`
   (priority 2599) runs before `proxy-rewrite` (1008), and a route-level `proxy-rewrite` replaces the one in
   `backend-common`. *Resolved:* no strip. Session routes match only when `Authorization` and `X-API-Key` are absent;
   `access_token_in_authorization_header` sets the header. `Cookie` is removed towards the backend instead (safe: runs after the plugin).
2. **Refresh-token rotation races with cookie sessions** (parallel XHRs refresh with the same refresh token; Auth0
   reuse detection revokes the family). *Resolved:* Keycloak keeps "Revoke refresh token" off (its default, now explicit
   in the realm); Auth0 guide: rotation off, or a reuse interval of at least 60 seconds. Gateway test sends parallel requests across an expiry.
3. **The stub IdP cannot run a code flow.** *Resolved:* `deploy/apisix/test/stub-idp.py` (python3, already required):
   authorize, token (checks secret and PKCE verifier, refresh grant, short `exp`), end-session; the test drives curl with a cookie jar.
4. **Existing checks change** (`run.sh` and `kind-test.sh` expect 200 on `/`; ZAP scans a redirect). *Resolved:* listed in
   the plan; kind checks a public path and the 302; ZAP scans the public pages and the API, recorded in `security-scans.md`.
5. **Helm upgrade breaks** (new required Secret, IdP client changes). *Resolved:* breaking change in CHANGELOG with the upgrade steps; `oidc.uiClientId` removed.
6. **Goal 5 was wrong:** `Authorization: Bearer trsk_…` is answered 401 today. *Resolved:* claim removed; behaviour unchanged.

## Major

7. Session timeouts: lua-resty-session v4 options (`idling_timeout`, `rolling_timeout`, `absolute_timeout`);
   `session.cookie.lifetime` is a deprecated alias. *Resolved:* flat options set explicitly (checked against the 3.21 schema).
8. `Secure` has no default in v4. *Resolved:* `cookie_secure: true`, cookie name `__Host-tracersaurus`, `HttpOnly`, `SameSite=Lax` set explicitly.
9. Signed-out page: `nginx try_files` serves the SPA, whose `/me` call would 401 and reload; its assets sit behind the
   handshake. *Resolved:* `ui-public` route for `/signed-out`, `/config.json` and the static build files; the app does not call `/me` on `/signed-out`.
10. API factory list incomplete. *Resolved:* the change is in `makeClient` plus the hand-written upload and download in `sboms-api.ts`.
11. Dev-mode sign-out detection. *Resolved:* `me().devMode`. Name clash with `SessionService` avoided: `AuthService` is rewritten in place.
12. `/mcp` on session routes has no use case and breaks with `oidc_mcp_audience`. *Resolved:* session routes cover `/api/*` only.
13. Missing scenarios and IDs (renewal, refresh failure, replicas, CSRF header from the UI, reload throttle). *Resolved:* REQ-AUTH-026 to 028 added.
14. CSRF 403 body cannot carry a per-request `traceId` (static `response-rewrite`). *Accepted deviation:* problem body with a
    documented `type`, the trace id in `X-Request-Id`; the openapi already documents 403 on writes, so no spec change.
15. Logout: Auth0 needs RP-initiated logout for `end_session_endpoint`. *Resolved:* in the Auth0 guide. Logout CSRF (GET `/logout` cross-site) accepted and noted.
16. `client_id` on the bearer pre-check must stay the audience (Auth0's app id differs). *Resolved:* stated; `OIDC_CLIENT_ID` default set in Compose and Helm.

## Nits (resolved unless noted)

* CSRF header added to `cors.allow_headers`. `vars` with `OR` written out and loaded by the gateway test.
* `set_id_token_header`, `set_userinfo_header` default true: set false on every session route.
* `use_nonce: true`, `accept_unsupported_alg: false` (the plugin defaults are false and true).
* Gateway and Helm files are exempt from test-first (architecture.md G10); the completion report lists it.
* Removed frontend specs (`auth.settings.spec.ts`, `return-url.spec.ts`) go with the code they test; listed in the report.
* Helm copy of `apisix.yaml` differs from `deploy/apisix/` (no scheme vars): kept as each is, and noted. *Not changed here.*
* `secret_fallbacks` for session secret rotation: not in the 3.21 plugin schema; rotation signs everyone out (documented).
