# Configuration

The service reads one typed configuration at start (task T1.2, [#18](https://github.com/uid09552/tracersaurus/issues/18)). Sources, lowest to highest precedence:

1. built-in defaults;
2. a TOML file, given by `--config <file>` or `TRACERSAURUS_CONFIG`;
3. environment variables;
4. command-line flags.

The result is validated once. An invalid value stops the process with exit status 1 and a message that lists every problem and names its key; secret values are never printed. The loaded configuration is logged at start with secrets shown as `[redacted]`.

Keys are flat. The environment variable for a key is `TRACERSAURUS_` plus the key in upper case. An empty variable counts as unset. Variables that name no key (`TRACERSAURUS_OIDC_CLIENT_ID` belongs to the UI image) are ignored. An unknown key in the file is an error.

| Key | Default | Allowed | Flag |
| --- | --- | --- | --- |
| `bind` | `127.0.0.1:8080` | `host:port`; loopback by default, set explicitly to expose the service | `--bind` |
| `max_body_bytes` | 1048576 | 1 to 67108864 | `--max-body-bytes` |
| `request_timeout_secs` | 30 | 1 to 300 | `--request-timeout-secs` |
| `database_url` | none | `postgres://` or `postgresql://` URL. **Secret** (carries the password); no flag | |
| `db_pool_size` | 10 | 1 to 100 | |
| `db_connect_timeout_secs` | 5 | 1 to 60 | |
| `oidc_issuer` | none | `https://` URL; `http://` only for `localhost`, `127.0.0.1` or `[::1]`. Needs `oidc_audience` | |
| `oidc_audience` | none | 1 to 200 characters from `A-Z a-z 0-9 . _ : / -`. Needs `oidc_issuer` | |
| `tenant_claim` | `tenant` | 1 to 64 characters from `A-Z a-z 0-9 . _ : / -` | |
| `role_claim` | `roles` | same | Both claim names may be dotted paths into nested claims (`realm_access.roles`). |
| `token_max_lifetime_secs` | 3600 | 60 to 86400 | Longest accepted token lifetime (`exp` minus `iat`). Longer tokens get 401. |
| `jwks_url` | none | `http://` or `https://` address | The issuer's key set. Default: taken from the issuer's OIDC discovery document. Needs `oidc_issuer`. `https://` is verified against the system trust store ([ADR 0017](../decisions/0017-https-for-identity-provider-keys.md)); there is no switch to skip that. `http://` is accepted only for `localhost`, `127.0.0.1` and `[::1]`. The service refuses to start with any other address, or with an `https://` address when the system has no CA certificates (set `SSL_CERT_FILE` or `SSL_CERT_DIR`). |
| `rate_limit_per_minute` | 600 | 1 to 1000000 | Requests per source address |
| `oidc_mcp_audience` | none | Same rules as `oidc_audience`. Needs `oidc_audience` | Token audience for `/mcp` only. Without it `/mcp` takes the tokens of `oidc_audience`. With it each audience is refused on the other's routes; API keys work on both |
| `mcp_rate_per_minute` | 600 | 0 to 1000000 | MCP calls per caller (one API key, or one user); 0 switches it off |
| `write_rate_per_minute` | 300 | 0 to 1000000 | Writes (POST, PUT, PATCH, DELETE, REST and MCP) per tenant; 0 switches it off |
| `max_concurrent_requests` | 512 | 1 to 100000 | Requests handled at once; more get a 503 problem with `Retry-After`. |
| `shutdown_grace_secs` | 25 | 1 to 300 | After SIGTERM, in-flight requests get this long to finish before they are closed. |
| `metrics_bind` | none (off) | socket address | Address of the Prometheus `/metrics` listener. Keep it off the public network: it is not authenticated. See `docs/guides/observability.md`. |
| `quota_projects` | 1000 | 0 or more | Projects one tenant may have. Beyond it, creating one is a 429 problem naming the limit. 0 switches the limit off. |
| `quota_services` | 10000 | 0 or more | Services one tenant may have (429). |
| `quota_sboms` | 100000 | 0 or more | SBOM revisions one tenant may have (429). |
| `quota_sbom_bytes` | 10737418240 | 0 or more | Bytes of SBOM files one tenant may store. An upload beyond it is a 413 problem. |
| `change_log_retention_days` | none (keep everything) | 30 to 36500 | Days the change history is kept. `tracersaurus migrate` stores it in the database and the worker removes older entries, so set it where `migrate` runs; without it, `migrate` keeps everything again. See [operations](operations.md#change-history-retention). |
| `webhook_allowed_hosts` | empty (webhooks off) | hosts, separated by commas in the environment, a list in the file | Hosts [webhooks](operations.md#webhooks) may go to: `hooks.example.com`, `*.example.org` (one or more labels in front) or `relay.internal:8443`. Without a port it is 443. The same value for `serve` and `worker`. |
| `webhook_private_hosts` | empty | exact host names, as above, without port | Allowed hosts that may resolve to private addresses (`10/8`, `172.16/12`, `192.168/16`, `100.64/10`, `fc00::/7`). Loopback, link-local and metadata addresses stay refused. |
| `webhook_signing_key` | none | at least 32 random bytes in base64 (`openssl rand -base64 32`). **Secret**; no flag | Signing secrets of webhooks are derived from it. Required with `webhook_allowed_hosts`: without it, or with a shorter one, no command starts. Changing it changes every webhook's secret. |

The OIDC keys, claim names and token lifetime are used since T1.5. The database keys are used since T1.3, the limits since T1.6.

**Dev mode is not configuration.** `--dev-mode` (T1.12) is a command-line flag only. `dev_mode` in the file is rejected, and a `TRACERSAURUS_DEV_MODE` variable is ignored, so a copied file or environment cannot turn authorization off.

Example file:

```toml
bind = "0.0.0.0:8080"
db_pool_size = 20
oidc_issuer = "https://id.example.org/realms/acme"
oidc_audience = "tracersaurus"
```

Put the database URL in the environment (`TRACERSAURUS_DATABASE_URL`, from a Kubernetes Secret), not in a file that is committed.

The quotas are checked before the write and are not atomic with it: concurrent writers can overshoot a count limit by their number. API keys per user are limited in the API key use case (25 active keys).
