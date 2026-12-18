# ADR 0008: Dev mode and its safeguards

* Status: Proposed
* Date: 2026-12-12
* Approver: —
* Task: T0.7 (g), [#12](https://github.com/uid09552/tracersaurus/issues/12)
* Design: [docs/designs/auth-rbac-mcp.md](../designs/auth-rbac-mcp.md) section 6

## Context

Developers and tests need to run the service without an identity provider. Turning authentication off is the most dangerous switch in the system, so how it is turned on and what stops it from reaching a shared environment is an architecture decision (AGENTS.md hard rule 10).

## Options

**A. A command-line flag `serve --dev-mode` with safeguards** (the README and design).
**B. An environment variable or config key.** Easy to copy into a shared deployment by accident. Rejected in the design.
**C. A compile-time Cargo feature.** A release build cannot enable it at all. Stronger, but the flag was asked for; it remains a fallback if the safeguards prove weak.
**D. A bundled fake identity provider** issuing real tokens locally. Exercises the real auth path, but heavier for the fast loop; the compose stack (T1.20) uses Keycloak for that purpose.

## Recommendation

**A**, with the nine safeguards of the design as requirements (REQ-DEV-001 to REQ-DEV-010 in [docs/requirements/dev-mode.md](../requirements/dev-mode.md)):

1. Refuse to start unless every bind address is loopback; no override.
2. Refuse to start if an OIDC issuer is configured.
3. Log `DEV MODE: authorization is disabled` at startup and every 60 seconds.
4. Every response carries `X-Tracersaurus-Dev-Mode: true`; `GET /me` returns `devMode: true`, `authMethod: dev`.
5. The UI shows a permanent banner.
6. Command line only: no environment variable, no config key.
7. The Docker entry point and Helm chart never pass it; a chart test fails if any template contains `--dev-mode`.
8. The tenant name `demo` is reserved: outside dev mode a token or `tenant create` for `demo` is rejected.
9. Tests for each of the above.

Every request runs as user `dev`, role `user`, tenant `demo` (created at startup if missing). Row-level security still applies. `--dev-role viewer` (design open question 3) is **recommended yes**: it lets the UI's read-only behavior be tested without Keycloak, and it only lowers rights.

## Decision

Pending approval.

**Proposed answers from the T0.7a review** (2026-12-13; a person confirms or changes them; see [the design](../designs/auth-rbac-mcp.md), sections 6 and 12). Open question 3: yes, `--dev-role viewer`. Added safeguards: only loopback IP addresses (no `0.0.0.0`, no hostnames), `Host` and `Origin` checks against DNS rebinding, a real `dev` user row, tokens and keys ignored in dev mode, warning every 60 seconds.

## Consequences

* **Security.** A02: the loopback and no-issuer rules stop the common accident; the reserved tenant keeps dev data unreachable in a real deployment that shares the database.
* **Operations.** CI deployment manifests, the Dockerfile and Helm chart are checked for the flag.
* **Rollout.** T1.12.

## Amendment: local development compose file (2026-12-18)

**Context.** `make stack-up-dev` should run the whole stack in containers without Keycloak and the gateway. Without an identity provider the backend needs `--dev-mode`, which REQ-DEV-009 and the CI guard forbid in every compose file.

**Options.** (A) Keep the backend on the host with cargo; no change to the rule. (B) One named compose file may pass the flag, under strict conditions. A person chose B in the session of 2026-12-18.

**Decision (B).** Exactly one file, `deploy/compose/compose.dev.yaml`, may contain `--dev-mode`. Conditions: the backend uses the host network and binds `127.0.0.1` (dev mode refuses anything else), no port is published beyond loopback, and the file is used only by `make stack-up-dev`. The Dockerfile, Helm chart, CI workflows, `compose.yaml` and every other file stay forbidden; the guard checks the path exactly.

**Consequences.** The flag now exists in one deploy-directory file, so a copy of that file into a shared environment would enable it; the loopback and no-issuer refusals of dev mode still stop that.
