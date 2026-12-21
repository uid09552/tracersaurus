# Keycloak as the identity provider

Task T1.19 ([#35](https://github.com/uid09552/tracersaurus/issues/35)); design: [auth-rbac-mcp.md](../designs/auth-rbac-mcp.md) section 4. The example realm is `deploy/keycloak/realm-tracersaurus.json`. It is tested against the real backend and gateway (see "Test" below).

**It is an example for local work and for learning.** Its users share one published password; change or remove every user, secret and redirect address before you use it anywhere else.

## What the realm contains

| Part | Setting |
| --- | --- |
| Realm `tracersaurus` | HTTPS required for outside addresses, brute-force protection, access tokens live 5 minutes. |
| Realm roles | `viewer` (reads) and `user` (reads and writes). |
| Client `tracersaurus` | Confidential: the gateway's client for the browser login ([ADR 0020](../decisions/0020-gateway-oidc-login.md)), authorization code flow with **PKCE (S256)**, no password grant. Redirect addresses `https://tracersaurus.example.org/auth/callback` and `https://localhost:9443/auth/callback`, post-logout addresses `…/signed-out`. Its client id is also the audience the backend and the gateway's pre-check check. Replace the placeholder secret. |
| Client scope `tracersaurus` | The mappers below, the default scope of the client. |
| Refresh tokens | "Revoke refresh token" off (`revokeRefreshToken: false`): parallel requests of one browser session may renew with the same refresh token. |
| User attribute `tenant` | Declared in the user profile, **editable by administrators only**: a user cannot move themselves to another tenant. |

The scope's mappers put these claims in the **access token**:

| Claim | Source |
| --- | --- |
| `aud` = `tracersaurus` | audience mapper |
| `tenant` | the user attribute `tenant` |
| `roles` | the user's realm roles (a list) |
| `sub`, `name`, `preferred_username` | the user |

Users (password `tracersaurus-example`):

| User | Tenant | Roles | What the backend does |
| --- | --- | --- | --- |
| `acme-user` | `acme` | `user` | reads and writes in `acme` |
| `acme-viewer` | `acme` | `viewer` | reads in `acme` |
| `acme-both` | `acme` | `viewer`, `user` | `user` wins |
| `acme-norole` | `acme` | none | 403: no known role |
| `globex-user`, `globex-viewer` | `globex` | `user`, `viewer` | the same in tenant `globex` |

## How the tenant is chosen

The token carries exactly one tenant: the user's `tenant` attribute. It must equal a tenant name that exists in Tracersaurus ([tenants.md](tenants.md)), so create the tenants first:

```sh
tracersaurus tenant create acme
tracersaurus tenant create globex
```

A person in several tenants needs one user (or one token) per tenant. A valid token for a tenant that does not exist is 403.

## How roles are mapped

The `roles` claim lists realm roles. The backend ignores every value except `viewer` and `user`, and `user` wins over `viewer`. To use other role names in Keycloak, create the Tracersaurus roles as composite or add a mapper that renames them; a configurable mapping in the backend is not built yet ([authentication.md](authentication.md)).

## Backend settings

```toml
oidc_issuer = "https://keycloak.example.org/realms/tracersaurus"
oidc_audience = "tracersaurus"
# tenant_claim = "tenant"   # the defaults match this realm
# role_claim = "roles"
```

The backend fetches the issuer's discovery document and key set over HTTPS. For local work `http://localhost:8080/realms/tracersaurus` is accepted (loopback only).

## Gateway settings ([gateway.md](gateway.md))

```sh
OIDC_ISSUER=https://keycloak.example.org/realms/tracersaurus
OIDC_DISCOVERY_URL=https://keycloak.example.org/realms/tracersaurus/.well-known/openid-configuration
OIDC_AUDIENCE=tracersaurus
OIDC_CLIENT_SECRET=...   # a Secret; the secret of the client `tracersaurus`
OIDC_CLIENT_ID=tracersaurus
OIDC_SCOPE="openid profile"
OIDC_REDIRECT_URI=https://tracersaurus.example.org/auth/callback
OIDC_POST_LOGOUT_REDIRECT_URI=https://tracersaurus.example.org/signed-out
OIDC_SESSION_SECRET=...  # a Secret; `openssl rand -hex 32`
```

The gateway runs the browser login and forwards the session's access token; it rejects bad tokens early; the backend validates every token again.

## UI settings

None: the gateway runs the login ([ADR 0020](../decisions/0020-gateway-oidc-login.md)).

## Run Keycloak with the realm

```sh
docker run --rm -p 8080:8080 -e KC_BOOTSTRAP_ADMIN_USERNAME=admin -e KC_BOOTSTRAP_ADMIN_PASSWORD=change-me \
  -v "$PWD/deploy/keycloak/realm-tracersaurus.json:/opt/keycloak/data/import/realm.json:ro" \
  quay.io/keycloak/keycloak:26.4.0 start-dev --import-realm
```

(`start-dev` is for development only.) The realm file defines its own client scopes, so Keycloak does not add its default ones (`profile`, `email`, `roles`); the `tracersaurus` scope supplies `sub`, `name` and `preferred_username`. A token without `sub` is refused by the backend.

## Test

`backend/scripts/with-postgres.sh deploy/keycloak/test/run.sh` (CI: `.github/workflows/keycloak.yml`) starts Keycloak 26.4.0 from its GitHub release (pinned checksum) with the realm, the backend and the gateway, logs in as the example users and checks: the claims in the token; tenant and role at the backend (including `user` over `viewer`, no role is 403, an unknown tenant is 403, a token without the scope or audience is 401); and the same through the gateway, including a browser login with Keycloak's login form (`test/gateway-login.sh`), the session's token at the backend and logout. It needs Java 21, Docker, `jq`, `curl`, `openssl`, a built backend and a Postgres server.
