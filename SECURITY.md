# Security policy

## Reporting a vulnerability

Please do not open a public issue. Use GitHub's private vulnerability reporting for this repository (Security tab, *Report a vulnerability*). Include the version, what you did, what you expected and what happened. Do not include real customer data.

We aim to acknowledge a report within 5 working days and to tell you the plan within 15 working days. If private reporting is not available, open an issue that says only that you have a security report, without details, and a maintainer will contact you. Reports are handled by the maintainers; there is no bug bounty.

## Supported versions

The latest release (tag `vX.Y.Z`) and `main`.

## What we do

* Tenant isolation is enforced by PostgreSQL row-level security and tested across tenants ([tenant-isolation.md](docs/guides/tenant-isolation.md)).
* The rules every change is checked against are in [docs/guardrails/security.md](docs/guardrails/security.md) (OWASP Top 10:2025).
* Authentication, roles and API keys: [authentication.md](docs/guides/authentication.md). Development mode bypasses login and is never part of images, the Helm chart or shared environments ([dev-mode.md](docs/guides/dev-mode.md)).
* Dependencies are checked with `cargo-deny` (advisories, licenses).
* CI runs a dependency audit, a secret scan, a scan of both container images and an OWASP ZAP baseline ([security.yml](.github/workflows/security.yml)).

## Known gaps

* Published images and the Helm chart are not signed yet ([#285](https://github.com/uid09552/tracersaurus/issues/285)).
* Tracersaurus does not match CVEs and does not store vulnerability data; use a scanner for that.
