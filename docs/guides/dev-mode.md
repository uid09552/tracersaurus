# Dev mode

`tracersaurus serve --dev-mode` runs the service **without authorization**, for
your own machine ([design section 6](../designs/auth-rbac-mcp.md)). It needs a
migrated database (`database_url`); it creates the tenant `demo` on start.

```sh
tracersaurus migrate
tracersaurus serve --dev-mode        # listens on 127.0.0.1:8080 by default
tracersaurus serve --dev-mode --dev-role viewer   # the same, read-only
```

Safeguards (all refuse to start, there is no override):

* `bind` and `metrics_bind` must be loopback (`127.0.0.1`, `::1`).
* No `oidc_issuer` may be configured.
* The flag exists only on the command line: not as an environment variable
  and not as a configuration key. `TRACERSAURUS_DEV_MODE=true` does nothing.

While it runs:

* `DEV MODE: authorization is disabled` is logged at startup and every 60 seconds.
* Every response carries `X-Tracersaurus-Dev-Mode: true`.
* Only the `Host` values `localhost`, `127.0.0.1` and `[::1]` are served, and a
  request with another `Origin` gets 403 (DNS rebinding, cross-site calls).
* The tenant name `demo` cannot be created with `tenant create` (it is
  reserved for dev mode).

* Every request runs as the real user record `dev` (role `user`) in tenant `demo`.
  With `--dev-role viewer` the role is `viewer`, to test read-only behavior (`--dev-role` needs `--dev-mode`; only `user` and `viewer` are accepted).
  Tokens and API keys are ignored. `GET /api/v1/me` returns `devMode: true` and
  `authMethod: dev`.

**Not built yet:** `--dev-role viewer` (needs its approval, open question 3) and
the Helm chart test (no `--dev-mode` in any template), which waits for the chart (T1.11).
