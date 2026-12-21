# Auth0 as the identity provider

Task T1.19 ([#35](https://github.com/uid09552/tracersaurus/issues/35)); design: [auth-rbac-mcp.md](../designs/auth-rbac-mcp.md) section 4.

**Not tested against a live Auth0.** It needs an external account, so this guide is checked by tests of the Action (`node --test deploy/auth0/post-login-action.test.cjs`) and by a check that the files hold only placeholders. The backend and gateway settings are the same as in the [Keycloak example](oidc-keycloak.md), which is tested end to end. Every name below (`example.eu.auth0.com`, `tracersaurus.example.org`) is a placeholder; use your own.

## 1. The API

In the Auth0 dashboard, **Applications, APIs, Create API**:

* **Identifier** (the audience): `https://api.tracersaurus.example.org`. It is only a name; it does not have to resolve.
* **Signing algorithm**: `RS256`.
* **Maximum access token lifetime**: at most 3600 seconds (the backend's `token_max_lifetime_secs`).
* **Enable RBAC** and **Add permissions in the access token** is not needed: roles come from the Action below.

## 2. The application

**Applications, Create Application, Regular Web Application.** The gateway is a confidential client that runs the login for the UI ([ADR 0020](../decisions/0020-gateway-oidc-login.md)); a *Single Page Application* from an earlier version must be replaced.

* **Allowed Callback URLs**: `https://tracersaurus.example.org/auth/callback`.
* **Allowed Logout URLs**: `https://tracersaurus.example.org/signed-out`.
* **Credentials**: client secret (`client_secret_basic` or `client_secret_post`); the secret goes into `OIDC_CLIENT_SECRET`.
* **Refresh Token Rotation**: off for this application, or a **reuse interval** of at least 60 seconds. Parallel requests of one session may renew with the same refresh token; with rotation and no reuse interval Auth0 revokes the whole token family and signs the user out.
* **Tenant settings, Advanced, RP-Initiated Logout End Session Endpoint Discovery**: on, so the gateway's logout also ends the Auth0 session. Without it, *Sign in again* signs the user in without asking.

The gateway asks for the API's audience (`authorization_params.audience`) and for `offline_access`, so it gets a refresh token.

## 3. Roles and tenants

* **User Management, Roles**: create the roles `viewer` and `user`, and assign them to users. (Other role names work if you map them in the Action.)
* **The tenant** goes in each user's **`app_metadata`**: `{ "tenant": "acme" }`. Only administrators can edit `app_metadata`. **Never use `user_metadata`**: users can change it, and a user could move themselves to another tenant. The tenant name must exist in Tracersaurus ([tenants.md](tenants.md)): `tracersaurus tenant create acme`.
* An Auth0 organization ID can also be used as the tenant claim if the operator
  verifies that Auth0 issues it only for an organization the caller is
  authorized to access. Set `TRACERSAURUS_TENANT_CLAIM=org_id` and provision
  the exact, case-sensitive organization ID as a tenant. This does not
  automatically provision tenants or change role requirements.

## 4. The Action

**Actions, Library, Build Custom**, trigger **Login / Post Login**. Paste `deploy/auth0/post-login-action.js` and set `NAMESPACE` to a URL you control (`https://tracersaurus.example.org/`). Then **Deploy** and drag it into **Actions, Triggers, post-login**.

The Action adds two claims to the access token, under that namespace (Auth0 refuses custom claims without one):

| Claim | Value |
| --- | --- |
| `https://tracersaurus.example.org/tenant` | the user's `app_metadata.tenant` |
| `https://tracersaurus.example.org/roles` | the user's roles, mapped to `viewer` and `user`; others are not sent |

A user without a valid tenant is denied at login. A user without a mapped role gets an empty list, and the backend answers 403. `user` wins over `viewer`.

## 5. Backend settings

```toml
oidc_issuer = "https://example.eu.auth0.com/"          # with the trailing slash: Auth0 puts it in `iss`
oidc_audience = "https://api.tracersaurus.example.org"
tenant_claim = "https://tracersaurus.example.org/tenant"
role_claim = "https://tracersaurus.example.org/roles"
```

Claim names with dots are looked up by their full name first, so the namespace works as it is.

## 6. Gateway settings ([gateway.md](gateway.md))

```sh
OIDC_ISSUER=https://example.eu.auth0.com/
OIDC_DISCOVERY_URL=https://example.eu.auth0.com/.well-known/openid-configuration
OIDC_AUDIENCE=https://api.tracersaurus.example.org
OIDC_CLIENT_ID=<the Regular Web Application's client id>
OIDC_CLIENT_SECRET=...   # a Secret: the application's client secret, for the code exchange
OIDC_SCOPE="openid profile offline_access"
OIDC_REDIRECT_URI=https://tracersaurus.example.org/auth/callback
OIDC_POST_LOGOUT_REDIRECT_URI=https://tracersaurus.example.org/signed-out
OIDC_SESSION_SECRET=...  # a Secret; `openssl rand -hex 32`
```

The bearer pre-check keeps `OIDC_AUDIENCE` as its client id (Auth0's application id is not the audience).

`OIDC_ISSUER` must be exactly the token's `iss`, so with the trailing slash; the discovery address is separate for this reason.

## 7. UI settings

None: the gateway runs the login.

## Check your setup

Decode an access token (for example with `jwt.io`, only for test tokens) and look for: `iss` equal to `oidc_issuer`, `aud` containing the API identifier, the two namespaced claims, and a lifetime within `token_max_lifetime_secs`. Then `GET /api/v1/me` with the token shows the tenant and role the backend made of it.
