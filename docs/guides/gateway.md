# Gateway

Task T1.18 ([#34](https://github.com/uid09552/tracersaurus/issues/34)), [ADR 0013](../decisions/0013-gateway.md). Apache APISIX in standalone mode (no etcd, no Admin API) in front of the UI and the backend. Files: `deploy/apisix/config.yaml` (startup) and `deploy/apisix/apisix.yaml` (routes).

## What it does

| Path | Goes to | Checks at the gateway |
| --- | --- | --- |
| `/api/*`, `/mcp` with an `X-API-Key` header | backend | rate limit per key. The backend validates the key. |
| `/api/*`, `/mcp` otherwise | backend | bearer token pre-check (issuer, audience, signature through the JWKS, expiry); no token or a bad one is 401, a token for another audience 403. |
| `/healthz`, `/readyz`, `/metrics` | nowhere | 404. |
| everything else | frontend | rate limit per client address. |

On backend routes it also sets a request id (`X-Request-Id`), allows CORS only for `UI_ORIGIN`, limits bodies to 1 MiB (the backend's limit), sets security headers and timeouts, and **removes** incoming identity headers (`X-User-*`, `X-Tenant*`, `X-Forwarded-User`, `X-Userinfo`, token headers). Plain HTTP (port 9080) only redirects to HTTPS (port 9443). Prometheus metrics are on port 9091.

**The backend decides.** The pre-check rejects bad tokens early; the backend validates every token and key again and ignores identity headers. A viewer's write is refused by the backend (403), because the gateway does not know roles.

## Settings (environment, no secrets in files)

`BACKEND_ADDR`, `FRONTEND_ADDR`, `UI_ORIGIN`, `OIDC_ISSUER`, `OIDC_DISCOVERY_URL` (the issuer without a trailing slash plus `/.well-known/openid-configuration`; the chart derives it) and `OIDC_AUDIENCE` (the same values as the backend's `oidc_issuer` and `oidc_audience`; the audience is also the gateway's client id), `OIDC_CLIENT_SECRET`, `TLS_SNI`, `TLS_CERT` and `TLS_KEY` (PEM contents). In Kubernetes the secrets (`OIDC_CLIENT_SECRET`, `TLS_KEY`) come from Secrets. APISIX reads environment variables when it starts; a changed variable needs a restart.

Routes are re-read every second when the file changes; the file must end with `#END`. Mount the Kubernetes ConfigMap as a directory, not as a single file (see the APISIX docs on standalone mode).

Behind a load balancer the client address is the balancer's, unless `nginx_config.http.real_ip_from` is set for it in `config.yaml`.

## Checks

* `deploy/apisix/lint.sh` (run by `make verify`): the file ends with `#END`, no secret in a file, no wildcard CORS, `ssl_verify` on, bearer-only with `unauth_action: deny`, identity headers removed, HTTPS redirect, no Admin API. `lint.test.sh` shows each rule fails on a broken copy.
* `make docker-test-gateway` (CI: `.github/workflows/gateway.yml`): starts the image with these files in front of stub backend, frontend and identity provider and checks: no token, a bad token, an expired one, a wrong audience or issuer, another key and `alg: none` are rejected; a valid token and an API key reach the backend; forged identity headers do not; `/healthz`, `/readyz` and `/metrics` are 404; headers, CORS, body limit, rate limit, metrics, no Admin API and no configuration errors in the log. It needs Docker, openssl, curl and python3 and uses ports 9080, 9443, 9091 and 18080 to 18082.

Not covered here: a viewer's write (403) needs the backend and a write operation (T2.1); the end-to-end role test runs against the [local stack](compose.md) (T1.20).
