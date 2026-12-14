# ADR 0007: API keys per user

* Status: Accepted
* Date: 2026-12-12
* Approver: max rgbg ("T4.3 freigegeben", in the session that implemented T4.3)
* Task: T0.7 (f), [#12](https://github.com/uid09552/tracersaurus/issues/12)
* Design: [docs/designs/auth-rbac-mcp.md](../designs/auth-rbac-mcp.md) section 5

## Context

Pipelines and MCP clients need credentials that work without an interactive login. The README says keys belong to a person, are created in the settings page, carry `user` or `viewer` and never more than their owner, are shown once and stored as a hash.

## Options

**A. Personal keys, `trsk_<id>_<secret>`, SHA-256 of the secret stored** (the design's proposal).
* The `id` finds the row without a scan; 256 random bits make a fast hash safe; a recognizable prefix helps secret scanners.

**B. Personal keys with a slow password hash** (Argon2id).
* Protects low-entropy secrets, which we do not have. Costs CPU on every request.

**C. Tenant-wide pipeline keys created by an admin.** Rejected in the design (no owner, no natural end of life, and no admin role exists).

**D. OAuth client credentials at the identity provider.** No secrets in Tracersaurus, but every pipeline needs a provider client, and the README asks for keys in the settings page.

## Recommendation

**A**, with these rules:

* `id`: 12 characters of lowercase base32 from 60 random bits. `secret`: 32 bytes from the operating system's secure random source, base32 without padding. Prefix `trsk_<id>` is the only part shown in lists and logs.
* Stored: `tenant_id`, `id`, owner, name, role, `sha256(secret)`, `created_at`, `expires_at` (required, at most 365 days ahead), `last_used_at` (updated at most once a minute), `revoked_at`.
* Compare hashes in constant time.
* Effective role at each use: the lower of the key's role and the owner's current role. The owner's current role is the role from their most recent token, stored on the user record at each login; an owner with no stored role or removed from the tenant makes the key fail (401).
* Keys cannot manage keys: `/me/api-keys` requires a JWT session (or dev mode).
* A user sees and revokes only their own keys; others' keys are 404.
* Failed key attempts are rate limited per source address and per key `id` (T1.6).
* Sent as `X-API-Key`; MCP also accepts `Authorization: Bearer trsk_…`.
* Every write made with a key records the key `id` and owner (`source: ci`).

## Decision

Option A, approved with T4.3. Three details of the implementation differ from the recommendation above, and are part of what was approved with the pull request:

* **Lookup without `SECURITY DEFINER`.** A `SECURITY DEFINER` function cannot read a table with forced row-level security, so the key id is resolved through a small global table `api_key_index (id, tenant_id)` (insert-only for the application role, listed in `GLOBAL_TABLES`). It holds no secret, no hash and no owner. The key row itself is read only inside the tenant transaction.
* **Hashing in Postgres.** No new dependency was added: SHA-256 is computed by Postgres (`sha256(convert_to(secret, 'UTF8'))`) at creation and at authentication, and the hashes are compared in SQL. The comparison is therefore not constant time; the attacker cannot choose hash bits, and unknown ids do a dummy hash so timing does not reveal them. The secret travels as a bind parameter, so Postgres statement logging (off by default) would expose it. Operators must not enable `log_statement` with parameters in production.
* **Randomness** is read from `/dev/urandom`; base32 is hand-written and tested against the RFC 4648 vectors.

Not done in T4.3: MCP acceptance of `Authorization: Bearer trsk_…` (T8b.2). The failed-attempt limiter is in memory per instance.

**Proposed answers from the T0.7a review** (2026-12-13; a person confirms or changes them; see [the design](../designs/auth-rbac-mcp.md), section 5). The owner's role is the one stored at the owner's last JWT request and a key is rejected when it is older than 30 days (`key_owner_max_staleness`), which is the accepted gap and its bound. Key failures all return the same 401. The audit source is `apiKey`, as in the contract, not `ci`. The key id is looked up through one narrow `SECURITY DEFINER` function before the tenant is known. Default key lifetime 90 days, maximum 365. Failed-attempt limits count per source address, not per key id alone.

## Consequences

* **Security.** A04: high-entropy secrets, only a hash stored. A06: a stolen key cannot mint keys and expires within a year. A09: keys never logged. Secret scanning can match `trsk_[a-z2-7]{12}_[A-Z2-7]{52}`.
* **Known gap.** A demoted owner's keys lose rights only when the owner logs in again with the new role, or when the key expires. "Admin actions on other people's keys" stays under "Later" in tasks.md.
* **Rollout.** T4.3 (API), T4.7 (settings page), T8b.2 (MCP).
