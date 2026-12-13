# ADR 0003: Authentication with OIDC and JWT, two roles

* Status: Proposed
* Date: 2026-12-12
* Approver: —
* Task: T0.7 (b), [#12](https://github.com/uid09552/tracersaurus/issues/12)
* Design: [docs/designs/auth-rbac-mcp.md](../designs/auth-rbac-mcp.md) sections 3 and 4 (draft, reviewed in T0.7a)

## Context

People log in through an OIDC identity provider. The backend must decide, on every request, who the caller is, which tenant they act in, and whether they may read or write. The README fixes two roles, `user` (read and write) and `viewer` (read only), taken from a token claim.

## Options

**Token handling**
* **A1. The backend validates the JWT itself** against the issuer's JWKS on every request (gateway pre-check optional, ADR 0013).
* **A2. Trust identity headers set by the gateway.** Fewer crypto paths in the backend, but any route that reaches the backend without the gateway is open.
* **A3. Opaque tokens with introspection.** One network call per request to the provider.

**Roles**
* **B1. Two roles from a configurable claim** (`roles` by default), with an optional mapping from provider role names.
* **B2. The four roles of the earlier draft** (viewer, editor, tenant-admin, ci-writer). Rejected in the auth design (section 11).

**JWT crate**
* **C1. `jsonwebtoken`** 12.x (MIT, very widely used, maintained; features `aws_lc_rs` or `rust_crypto`).
* **C2. `jwt-simple`** 0.15 (ISC, maintained). Smaller user base.

## Recommendation

**A1, B1, C1.**

* Accept only asymmetric algorithms (RS256, RS384, RS512, PS256, ES256, ES384, EdDSA) as listed in the JWKS; `none` and HMAC are rejected before signature checks. The algorithm comes from the key, never from the token header alone.
* Validate `iss`, `aud`, `exp`, `nbf` (60 seconds leeway at most), signature and `kid`. An unknown `kid` triggers at most one JWKS refresh per minute; otherwise 401.
* Tenant claim (default `tenant`) maps to exactly one tenant by name (ADR 0015). Missing or unknown tenant: 403. Tenant `demo` outside dev mode: 403 (ADR 0008).
* Role claim (default `roles`, string or array). Unknown values are ignored; if no known role remains, 403. If both are present, `user` wins.
* A user record is created on the first request for a `(tenant, sub)` pair (T1.5).
* The role check is central: an axum extractor reads `x-roles` for the matched operation, generated from [api/openapi.yaml](../../api/openapi.yaml); an operation without `x-roles` fails the build (deny by default).
* Crate: `jsonwebtoken` with the `rust_crypto` feature (pure Rust, no C build), pinned in `Cargo.toml` with the justification required by guardrail G9 when T1.5 adds it.

## Decision

Pending approval.

**Proposed answers from the T0.7a review** (2026-12-13; a person confirms or changes them; see [the design](../designs/auth-rbac-mcp.md), sections 4 and 12). Open question 1: no third role in v1, stage changes are audited. Question 2: one identity provider in v1, one tenant per token, users keyed on `(tenant, issuer, sub)`. Question 6: claim names default `tenant` and `roles` with dotted paths for nested claims and an optional role-name mapping; the provider in use is still to be named by the operator. Added rules: 60-second clock skew, `exp` required, maximum token lifetime 1 hour by default, access tokens only, JWKS refresh at most once a minute and one hour of cached keys when the endpoint is down.

## Consequences

* **Security.** A07: full claim validation, short token lifetime (15 minutes or less, set at the provider). A01: deny by default, role matrix test over every operation (T1.8). A10: an unknown or missing role means no access.
* **Operations.** One identity provider for all tenants in v1 (auth design open question 2; per-tenant providers are under "Later" in tasks.md). JWKS cached in memory.
* **Rollout.** T1.5 implements; the role matrix test lands with it.
