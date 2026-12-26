# Observability

## Request log

Every request writes one JSON log line (`tracing`, level from `RUST_LOG`, default `info`; 5xx are `error`):

```json
{"level":"INFO","fields":{"message":"request","trace_id":"3f6c…","method":"GET","route":"/projects/{id}","status":200,"duration_ms":4.2,"tenant_id":"…","user":"…"}}
```

* `trace_id` is the `X-Request-Id` of the response and the `traceId` of any problem body.
* `route` is the router's template, never the raw path. `tenant_id` and `user` appear once authentication has run (T1.5); until then they are left out.
* **Redaction by whitelist.** Only the fields above are logged: no headers (`Authorization`, `X-API-Key`, cookies), no query strings, no raw paths, no bodies. A test sends a token, an API key, a cookie and secrets in the query string and checks that none of them appears. New log fields need a reason; handlers must not log request data.

Authentication failures also emit `authentication rejected` with a `trace_id` and a fixed `reason` such as `missing_credentials`, `invalid_authorization_header`, or `invalid_token`. For a rejected JWT, a `JWT rejected` event in the authentication span provides a more specific fixed reason, such as `invalid_audience`, `invalid_issuer`, `expired_token`, or `token_lifetime_exceeded`. These diagnostics contain no token, claims, API key, or header values; client responses remain generic.

## Metrics

Set `metrics_bind` (for example `127.0.0.1:9090`) to start a separate listener that serves `GET /metrics` in Prometheus text format. It is off by default, never on the public port, and not authenticated: bind it to loopback or a cluster-internal address and scrape it from inside the cluster (a NetworkPolicy should allow only the monitoring namespace).

| Metric | Type | Labels |
| --- | --- | --- |
| `http_requests_total` | counter | `method`, `route`, `status` (rate and errors) |
| `mcp_tool_calls_total` | counter | `tool`, `outcome` (`ok`, `tool_error`, `denied`, `invalid`); only known tool names are labels |
| `http_request_duration_seconds` | histogram | `method`, `route` (duration) |
| `db_pool_connections`, `db_pool_in_use`, `db_pool_max` | gauge | none |
| `db_pool_saturation` | gauge | none; share of the pool in use, 1 means requests wait for a connection |
| `worker_jobs_parsed_total`, `worker_jobs_rejected_total`, `worker_jobs_skipped_total`, `worker_jobs_retried_total`, `worker_jobs_failed_total` | gauge | none; counts since the worker started (`tracersaurus worker` with `metrics_bind`), reset by a restart: use `increase()` in alerts |
| `change_log_purged_total`, `change_log_purge_failures_total` | gauge | none; change history entries removed past their retention period, and failed attempts, since the worker started |
| `webhook_deliveries_succeeded_total`, `webhook_delivery_retries_total`, `webhook_deliveries_failed_total` | gauge | none; deliveries answered with success, attempts queued again, deliveries given up (switched-off webhooks included, those refused because the queue was full not), since the worker started |
| `webhook_deliveries_purged_total`, `webhook_delivery_purge_failures_total` | gauge | none; deliveries and delivery jobs removed past their retention period, and failed attempts, since the worker started |

`route` is the template, or `unmatched` for requests no route handled, so a client cannot create labels by choosing paths. `method` is one of the standard methods or `OTHER`.

## Audit events

Use cases record logins, denials and writes through the `AuditLog` port (`application::ports`). The implementation writes one JSON line on the `audit` target with `action` (`login`, `denied`, `write`), `outcome`, `tenant_id`, `user`, `trace_id`, `resource` and `resource_id`. Events name who did what to which resource and never carry the data itself. Route the `audit` target to its own retention in the log pipeline. The use cases that emit them arrive with authentication (T1.5) and the write endpoints.

## Not yet

OTLP trace export is not part of this change; see the pull request for T1.9.
