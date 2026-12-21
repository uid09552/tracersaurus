# Local stack with Docker Compose

Task T1.20 ([#36](https://github.com/uid09552/tracersaurus/issues/36)). The whole system in containers with the topology of the [Helm chart](helm.md): PostgreSQL, backend, frontend, the APISIX [gateway](gateway.md) and Keycloak with the [example realm](oidc-keycloak.md). Files: `deploy/compose/`.

**For local work only.** Passwords are fixed examples, Keycloak runs `start-dev`, and the certificate is self-signed. The fast loop for coding stays `make dev` (no Docker).

```sh
make stack-up        # builds the images, migrates, creates the tenant acme, starts everything
```

Then open <https://localhost:9443> (accept the self-signed certificate) and sign in as `acme-user` (or `acme-viewer`, `acme-both`) with the password `tracersaurus-example`. Keycloak's admin console is at <http://localhost:8180> (`admin`, password `admin-local-only`, or `KEYCLOAK_ADMIN_PASSWORD`).

| Make target | What it does |
| --- | --- |
| `make docker-build` | Builds the backend and the UI image. |
| `make stack-up` | Makes a certificate (`deploy/compose/.local/`, ignored by git), builds, applies the migrations, creates the tenant `acme`, starts. |
| `make stack-down` | Stops it; the database is kept. |
| `make stack-reset` | Stops it and deletes the database. |
| `make stack-logs` | Follows the logs (`SERVICE=backend` for one). |
| `make stack-test` | End-to-end check, see below. |

Only the gateway (9443, and 9080 for the redirect) and Keycloak (8180) are published, on `127.0.0.1`. The database and the backend are not.

## How it is wired

* **The issuer is `http://localhost:8180/realms/tracersaurus` for everyone.** The browser needs a name it can reach, and the backend accepts plain http only for `localhost`. So the **backend shares Keycloak's network** (`network_mode: service:keycloak`) and reaches Keycloak on its own loopback; the gateway reaches the backend as `keycloak:8080`. In production the issuer is an https address and the backend has its own network (see the chart).
* The gateway fetches the key set from `http://keycloak:8180` (`KC_HOSTNAME_BACKCHANNEL_DYNAMIC`), while tokens keep the issuer above.
* The backend, the gateway and the UI run as in the chart: non-root, read-only root file system, no capabilities. The gateway keeps its generated configuration in a volume that a one-shot service prepares.
* The tenant `globex` of the example realm is not created, so `globex-user` shows what an unknown tenant gets (403). Create it with `docker compose -f deploy/compose/compose.yaml run --rm --no-deps backend tenant create globex`.
* The `worker` service parses uploaded SBOMs. There is no development-mode flag in the file: the backend validates real tokens.

## Test

`make stack-test` (CI: `.github/workflows/compose.yml`) starts a separate stack with the example realm plus a test client and checks, at the gateway: the browser login through the gateway with Keycloak's login form (the gateway is the confidential client, ADR 0020) and that the session's token works at the backend; the UI needs a session and the Signed-out page does not; the role test from the gateway guide: viewer and user, `user` wins, no role is 403, an unknown tenant is 403, no token or a token without the audience is rejected, forged identity headers change nothing; `/healthz` and `/metrics` are not reachable. It removes the stack afterwards (`KEEP_STACK=1` keeps it). It needs Docker with Compose, openssl, jq and curl, and uses the ports 8180, 9080 and 9443.

`SKIP_BUILD=1` uses images that exist already (`tracersaurus:local`, `tracersaurus-ui:local`, `tracersaurus-keycloak:local`).
