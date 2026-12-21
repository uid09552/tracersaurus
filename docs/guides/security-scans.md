# Security scans (T9.2)

Workflow `.github/workflows/security.yml` runs on pushes to `main`, on pull requests that touch
code or deployment files, and every Monday. HIGH and CRITICAL findings fail it.

| Job | What | Local |
| --- | --- | --- |
| dependencies | `cargo audit --deny warnings`, `npm audit --audit-level=high` (all dependencies, including build tooling) | `make security` |
| secrets | gitleaks over the whole history, rules in `.gitleaks.toml` | `docker run --rm -v "$PWD:/repo" ghcr.io/gitleaks/gitleaks:v8.30.0 detect --source /repo --config /repo/.gitleaks.toml` |
| images | Trivy on the backend and UI images (HIGH, CRITICAL, with a fix available), Trivy config scan of the compose files and the Helm chart | `make docker-scan-backend docker-scan-frontend` |
| zap | OWASP ZAP baseline (passive) against the kind deployment through the gateway; rules in `deploy/helm/zap.conf` | `ZAP_SCAN=1 make kind-test-helm` |

## Accepted findings

* `RUSTSEC-2026-0542` (`humantime` unmaintained, a transitive dependency): a warning, not a
  vulnerability; no fixed version exists. Re-check when the dependency is updated.
* ZAP warnings reviewed and ignored in `deploy/helm/zap.conf`: cacheable static content (10049), `style-src unsafe-inline` for Angular styles (10055), a number read as a time stamp in the stylesheet (10096), "Modern Web Application" (10109, informational), scanner out of date (10116).
* Add other accepted items to `.trivyignore` with a comment (id, reason, review date). None today.

## Fixed in this task

The build-time code generator `@hey-api/openapi-ts` pins `cross-spawn` 7.0.6 and `js-yaml` 4.2.0, which
have advisories (not shipped in the image; the production audit was already clean). `overrides` in
`frontend/package.json` lift them to patched versions.

## Threat model review

The ZAP baseline scans the pages that need no session (`/signed-out`, the build files) and the API: every other page is a redirect to the identity provider since the gateway runs the login ([ADR 0020](../decisions/0020-gateway-oidc-login.md)), and the kind cluster has no identity provider. Pages behind the login are not scanned.

See `docs/guardrails/security.md` for the rules and `docs/designs/auth-rbac-mcp.md` for tokens and
MCP. Tenancy is covered by the cross-tenant harness (`docs/guides/cross-tenant-harness.md`).
