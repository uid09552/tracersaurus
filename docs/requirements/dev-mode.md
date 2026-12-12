# Requirements: dev mode (DEV)

* Status: Proposed
* Approver: — (record name and date here on approval)
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))
* Scenarios: [features/dev-mode.feature](features/dev-mode.feature)
* Sources: README "Dev mode", [ADR 0008](../decisions/0008-dev-mode.md) (proposed), [auth design](../designs/auth-rbac-mcp.md) section 6

| ID | Requirement |
| --- | --- |
| REQ-DEV-001 | `tracersaurus serve --dev-mode` runs every request, without credentials, as user `dev` with role `user` in tenant `demo`, which is created at startup if missing. Row-level security still applies. |
| REQ-DEV-002 | Dev mode refuses to start unless every bind address is loopback. |
| REQ-DEV-003 | Dev mode refuses to start if an OIDC issuer is configured. |
| REQ-DEV-004 | A warning `DEV MODE: authorization is disabled` is logged at startup and at a fixed interval. |
| REQ-DEV-005 | Every response carries `X-Tracersaurus-Dev-Mode: true`; `GET /me` returns `devMode: true` and `authMethod: dev`. |
| REQ-DEV-006 | The UI shows a permanent banner while `devMode` is true. |
| REQ-DEV-007 | Dev mode can be turned on only by the command-line flag: no environment variable or config key enables it. |
| REQ-DEV-008 | Outside dev mode, the tenant `demo` is rejected: a token for it gets 403. |
| REQ-DEV-009 | The Docker image's entry point and the Helm chart never pass `--dev-mode`; a chart test fails if any rendered template contains it. |
| REQ-DEV-010 | Without the flag, unauthenticated requests are rejected (401). |
