# Requirements: authentication and roles (AUTH)

* Status: Proposed
* Approver: — (record name and date here on approval)
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))
* Scenarios: [features/auth.feature](features/auth.feature)
* Sources: README "Access control", [ADR 0003](../decisions/0003-authentication-and-roles.md), [auth design](../designs/auth-rbac-mcp.md) sections 3 and 4

Terms as in the [glossary](00-glossary.md).

| ID | Requirement |
| --- | --- |
| REQ-AUTH-001 | A request with a valid JWT (issuer, audience, expiry, not-before, signature, key ID) is authenticated; `GET /me` returns the subject, display name, tenant, role and `authMethod: jwt`. |
| REQ-AUTH-002 | A request with an invalid JWT gets 401: expired, wrong audience, wrong issuer, unknown `kid`, `alg: none`, a shared-secret algorithm, or a bad signature. A request without credentials gets 401. |
| REQ-AUTH-003 | A valid JWT whose tenant claim is missing or names no tenant gets 403. |
| REQ-AUTH-004 | A valid JWT whose role claim is missing or holds no known role gets 403. If it holds both `viewer` and `user`, the role is `user`. |
| REQ-AUTH-005 | Every operation allows exactly the roles in its `x-roles`: a `viewer` gets 403 on every write operation and succeeds on every read operation. |
| REQ-AUTH-006 | The first request of a `(tenant, subject)` pair creates a user record with the display name from the token; later requests reuse it. |
