# Security guardrails

Applies to every change to the API, UI, database, Helm chart and build. Check web-facing changes against the OWASP Top 10:2025 table and note in the pull request which items apply. Changing this file needs human approval (G3). Design for roles, keys, dev mode and MCP: [auth-rbac-mcp.md](../designs/auth-rbac-mcp.md).

## Non-negotiable

1. **Tenant isolation.** One shared schema, `tenant_id` on every table, Postgres row-level security with `FORCE ROW LEVEL SECURITY`, a non-owner database role without `BYPASSRLS`. The tenant is set per transaction from the validated token, never from a request parameter. No tenant set means zero rows.
2. **Every REST operation and MCP tool has a cross-tenant negative test** (403 or 404), including graph and reverse-lookup queries.
3. **Roles:** `user` (read and write) and `viewer` (read only), from a JWT claim. A missing or unknown role means no access. The check is central, driven by `x-roles`, deny by default.
4. **JWT:** validate issuer, audience, expiry, signature and `kid`; asymmetric algorithms only; reject `alg: none` and shared secrets; short-lived tokens.
5. **API keys belong to a person.** Hash only, shown once, expiry required (at most 365 days), role never above the owner's current role, revocable at once, rate limited, never logged. A key cannot create or list keys.
6. **Dev mode (`--dev-mode`) is the only sanctioned bypass of authorization.** Allowed only if: every bind address is loopback; no OIDC issuer is configured; the flag comes from the command line only (no environment variable or config key); a warning is logged at startup and periodically; responses carry `X-Tracersaurus-Dev-Mode: true`; the UI shows a banner; the tenant name `demo` is rejected in normal mode. The Docker entry point and Helm chart never pass the flag (chart test). No other path may skip authentication or authorization.
7. **MCP follows the same checks as REST** through the same use cases, tenant wrapper and role check. A viewer sees no write tools. Free text returned to an AI client (release notes, tags, SBOM fields) is size-capped data, marked as such, because it can carry instructions aimed at the assistant. Every tool call is audit logged without secrets.
8. **No vulnerability data is stored.** Vulnerability and VEX sections of SBOMs are ignored.

## OWASP Top 10:2025

| # | Category | Rules here |
| --- | --- | --- |
| A01 | Broken access control | Role per operation in the spec. Deny by default. Check role, tenant and the specific object on the server for every request, REST and MCP. Row-level security as second line. Outbound work-item calls only to allowlisted base URLs (SSRF). |
| A02 | Misconfiguration | Dev-mode rules above. Helm: non-root, read-only root filesystem, dropped capabilities, resource limits, network policies. No debug endpoints in production. Headers: CSP, `X-Content-Type-Options`, `Referrer-Policy`, HSTS. CORS only for the UI origin. Secure defaults for bind addresses and admin interfaces. |
| A03 | Supply chain | Lockfiles committed. `cargo deny`, `cargo audit`, `npm audit`. Base images pinned by digest. Sign images, publish an SBOM for this product's images. Justify every new dependency. Allow-listed licenses and registries only ([architecture.md](architecture.md#dependencies-and-licenses)). |
| A04 | Cryptography | TLS everywhere, including to Postgres. Secrets only in Kubernetes Secrets or a vault, never in the repo, images, logs or errors. Environment variables are not a secret store. Vetted libraries only. SHA-256 for SBOM hashes. |
| A05 | Injection | Parameterized queries only. Validate and bound all input. SBOMs are hostile: size, nesting and component limits, no XML external entities, no decompression bombs. Markdown rendered with a sanitizer. No `bypassSecurityTrust*` without approval. No `Command` with untrusted strings. Uploads never written to paths built from user input; guard against traversal and symlinks. |
| A06 | Insecure design | Threat model features that touch tenancy, tokens, uploads, outbound calls or MCP. Rate limits and per-tenant quotas. Recursive queries: cycle protection, depth and node caps, statement timeout. Least privilege: the API role cannot alter schema; the worker needs a tenant context. |
| A07 | Authentication | OIDC authorization code with PKCE for the UI, run by the gateway as a confidential client: the code is exchanged in the back channel and the browser holds an `HttpOnly`, `Secure`, `SameSite=Lax` session cookie, never a token; session writes need the CSRF header ([ADR 0020](../decisions/0020-gateway-oidc-login.md)). One tenant and one role per token by documented claims. API keys: 256-bit random, hashed, constant-time compare. No passwords stored. |
| A08 | Integrity | Raw SBOMs immutable, stored by hash. Release facts append-only; corrections are new entries with a reason. CI builds from a clean checkout. Verify image signatures in the chart. No deserializing untrusted data into arbitrary types. `unsafe` Rust needs an ADR. |
| A09 | Logging | JSON logs with `traceId`, `tenantId`, user and action for logins, denials, uploads, release writes, amendments and MCP calls. Never log tokens, keys, secrets or SBOM contents. Alert on bursts of 401, 403 and 429. |
| A10 | Exceptional conditions | Fail closed: a failure in authorization, tenant lookup or SBOM parsing returns an error and writes nothing. No `unwrap` or `expect` in request paths. Timeouts and bounded retries on outbound calls. Errors never leak internals (stack traces, paths, SQL). |

## Checks in CI (to add with the first code)

* Schema lint: every table has `tenant_id` and an enforced policy.
* Cross-tenant test for every REST operation and MCP tool, generated from the spec and `api/mcp-tools.json`.
* Role matrix: every operation and tool as viewer, user and anonymous, compared with `x-roles`.
* Token tests: expired, wrong audience, wrong issuer, unknown key, `alg: none`, missing tenant claim, missing or unknown role.
* API key tests: shown once, revoked and expired rejected, role capped by the owner, keys cannot manage keys, never in logs.
* Dev-mode tests: refuses non-loopback bind, refuses with an issuer configured, normal start rejects unauthenticated requests, chart contains no `--dev-mode`.
* Hostile SBOM corpus: oversize, deep nesting, malformed, duplicate refs.
* `cargo deny`, `cargo audit`, `npm audit`, secret scan, `helm lint`, `kubeconform`, container scan, OWASP ZAP baseline against the kind deployment.
