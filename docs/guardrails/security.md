# Security guardrails

Applies to every change to the API, the UI, the database, the Helm chart and the build. Use the OWASP Top 10:2025 as the checklist. Before you finish a web-facing change, go through the table and note in the pull request which items apply. Changing this file needs human approval (guardrail G3).

## Non-negotiable for this product

1. **Tenant isolation.** One shared schema with `tenant_id` on every table, Postgres row-level security with `FORCE ROW LEVEL SECURITY`, a non-owner database role without `BYPASSRLS`. The tenant is set per transaction from the validated token and never from a request parameter. A query with no tenant set returns zero rows.
2. **Every endpoint has a cross-tenant negative test** (another tenant's token gets 403 or 404), including graph and reverse-lookup queries.
3. **No vulnerability data** is stored. Vulnerability and VEX sections of uploaded SBOMs are ignored.

## OWASP Top 10:2025 checklist

| # | Category | What to do here |
| --- | --- | --- |
| A01 | Broken access control | Role-by-endpoint matrix in the spec. Deny by default. Check role and tenant on the server for every request. Row-level security as the second line. CI tokens have a separate `ci-writer` role with only the release and SBOM write endpoints. Protect against SSRF: outbound work-item calls only go to allowlisted base URLs. |
| A02 | Security misconfiguration | Secure defaults in the Helm chart: non-root user, read-only root filesystem, dropped capabilities, resource limits, network policies. No debug endpoints in production. Security headers (`Content-Security-Policy`, `X-Content-Type-Options`, `Referrer-Policy`, `Strict-Transport-Security`). CORS allows only the configured UI origin. |
| A03 | Software supply chain failures | `Cargo.lock` and `package-lock.json` committed. `cargo deny`, `cargo audit`, `npm audit` in CI. Pin base images by digest. Sign images and publish an SBOM for this product's own images. Add a dependency only when needed, and name why in the pull request. |
| A04 | Cryptographic failures | TLS everywhere, including in-cluster traffic to Postgres. Secrets only in Kubernetes Secrets or a vault, never in the repo, images, logs or error bodies. Use vetted libraries. No home-made crypto. Hash uploaded SBOMs with SHA-256. |
| A05 | Injection | Parameterized queries only (no string-built SQL). Validate and bound every input. Treat uploaded SBOMs as hostile: size limit, nesting-depth limit, no XML external entities, no decompression bombs. Release notes are markdown rendered with a sanitizer. Angular templates never use `bypassSecurityTrust*` without approval. |
| A06 | Insecure design | Threat model per feature that touches tenancy, tokens, uploads or outbound calls. Rate limits and per-tenant quotas (storage, uploads, graph size). Recursive graph queries have cycle protection, depth and node caps and a statement timeout. |
| A07 | Authentication failures | OIDC with authorization code and PKCE for the UI. Validate issuer, audience, expiry, signature and `kid` on every token. Map the token to exactly one tenant by a documented claim. Short token lifetimes. No passwords stored by this service. |
| A08 | Software or data integrity failures | Raw SBOMs are immutable and stored by hash. Release facts are append-only: corrections are new entries with a reason. CI builds from a clean checkout. Verify signatures of images in the chart. No deserialization of untrusted data into arbitrary types. |
| A09 | Security logging and alerting failures | Structured JSON logs with `traceId`, `tenantId`, user and action for logins, role denials, uploads, release writes and amendments. Never log tokens, secrets or SBOM contents. Alert on bursts of 401, 403 and 429. |
| A10 | Mishandling of exceptional conditions | Fail closed. A failure in authorization, tenant lookup or SBOM parsing returns an error and writes nothing. Handle every `Result` in Rust (no `unwrap` or `expect` in request paths). Timeouts and bounded retries on every outbound call. Error responses never leak internals. |

## Service security rules

Also from [architecture.md](architecture.md).

* **Least privilege.** Each component, database role and token gets only what it needs. The API role cannot alter schema. The worker role cannot read other tenants' data without a tenant context.
* **Secrets.** Never hard-code or commit secrets, keys, tokens or production configuration. Load them through the deployment secret mechanism (Kubernetes Secrets or a vault). Ordinary environment variables are not a secret store.
* **TLS** for all network communication. Never disable certificate validation in production code.
* **Object-level authorization.** Authentication is not authorization. Check access to the specific object on every protected operation.
* **Unsafe Rust** needs an ADR, a written safety justification, minimal scope and focused tests.
* **Processes.** No `std::process::Command` with untrusted strings. Use argument arrays and validate the program and arguments.
* **Files.** Guard against path traversal, symlinks, temporary-file and permission problems. Uploaded SBOMs are never written to a path built from user input.
* **Secure defaults** for bind addresses, CORS, debug endpoints and admin interfaces.
* **No leaks.** No stack traces, internal paths, SQL or dependency details in responses or logs sent to clients.
* **Tests** cover authorization boundaries, malformed input, failure paths and secret redaction.
* **Licenses and sources.** Allow-listed licenses and registries only (see architecture.md, section 10).

## Checks in CI (to add with the first code)

* Schema lint: every table has `tenant_id` and an enforced policy.
* Cross-tenant negative test for every operation in the OpenAPI file.
* Token tests: expired, wrong audience, wrong issuer, unknown key, missing tenant claim.
* Hostile SBOM corpus: oversize, deep nesting, malformed, duplicate refs.
* `cargo deny`, `cargo audit`, `npm audit`, secret scan, `helm lint` plus `kubeconform`, container scan.
* Dynamic scan of the running API in a kind cluster (OWASP ZAP baseline).
