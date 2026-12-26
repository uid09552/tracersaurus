# Requirements: API keys (KEY)

* Status: Proposed
* Approver: — (record name and date here on approval)
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))
* Scenarios: [features/api-keys.feature](features/api-keys.feature)
* Sources: README "API keys per person", [ADR 0007](../decisions/0007-api-keys.md) (proposed), [auth design](../designs/auth-rbac-mcp.md) section 5, operations `createApiKey`, `listApiKeys`, `revokeApiKey`

| ID | Requirement |
| --- | --- |
| REQ-KEY-001 | A logged-in person creates an API key with a name, role and expiry (201). The response holds the full key `trsk_<id>_<secret>` once; it can never be read again. |
| REQ-KEY-002 | The expiry is required and at most 365 days ahead; the role defaults to the caller's role and cannot exceed it. Breaking either gets 422. |
| REQ-KEY-003 | `listApiKeys` lists only the caller's own keys, with name, prefix, role, expiry, last use and revocation, never the secret. Another person's key is 404 to revoke. |
| REQ-KEY-004 | A request with a valid key acts as the key's owner in the owner's tenant, with the lower of the key's role and the owner's current role. |
| REQ-KEY-005 | A revoked key, an expired key, an unknown key and a key with a wrong secret all get 401. Revocation takes effect at once. |
| REQ-KEY-006 | Keys cannot manage keys: `createApiKey`, `listApiKeys` and `revokeApiKey` called with an API key get 403. |
| REQ-KEY-007 | A key's secret never appears in logs, problem bodies or later responses; only the prefix `trsk_<id>` does. |
| REQ-KEY-008 | The UI settings page shows the profile and role read-only, lists my keys, creates a key (shown once with a copy button) and revokes a key after confirmation. |
| REQ-KEY-009 | The settings page shows the MCP client configuration as JSON next to the keys, with a copy button. After a key is created, the dialog and the page show the JSON with that key, until the page is left or reloaded or the key is revoked. The key is never stored in the browser. |
| REQ-KEY-010 | The settings page links to the API explorer (`/swagger/`), which opens in a new tab, and says to paste a key under "Authorize". The dialog that shows a new key has the same link. The UI never puts the key in the link or stores it. Approved by the user, 2026-12-26. |
