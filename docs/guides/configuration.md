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
| `role_claim` | `roles` | same | |
| `rate_limit_per_minute` | 600 | 1 to 1000000 | |
| `max_concurrent_requests` | 512 | 1 to 100000 | Requests handled at once; more get a 503 problem with `Retry-After`. |
| `shutdown_grace_secs` | 25 | 1 to 300 | After SIGTERM, in-flight requests get this long to finish before they are closed. |
| `metrics_bind` | none (off) | socket address | Address of the Prometheus `/metrics` listener. Keep it off the public network: it is not authenticated. See `docs/guides/observability.md`. |

The OIDC keys and the claim names are read and checked now and used by T1.5. The database keys are used since T1.3, the limits since T1.6.

**Dev mode is not configuration.** `--dev-mode` (T1.12) is a command-line flag only. `dev_mode` in the file is rejected, and a `TRACERSAURUS_DEV_MODE` variable is ignored, so a copied file or environment cannot turn authorization off.

Example file:

```toml
bind = "0.0.0.0:8080"
db_pool_size = 20
oidc_issuer = "https://id.example.org/realms/acme"
oidc_audience = "tracersaurus"
```

Put the database URL in the environment (`TRACERSAURUS_DATABASE_URL`, from a Kubernetes Secret), not in a file that is committed.
