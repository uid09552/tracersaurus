# Requirements: tenants (TEN)

* Status: Proposed
* Approver: — (record name and date here on approval)
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))
* Scenarios: [features/tenants.feature](features/tenants.feature)
* Sources: README "Multi-tenant", [ADR 0001](../decisions/0001-domain-model.md) invariant 1, [ADR 0002](../decisions/0002-tenant-isolation.md), [ADR 0015](../decisions/0015-tenant-provisioning.md) (proposed), [glossary](00-glossary.md) section 7
* Name-rule change: approved by the session participant (supplied name `allow tenant _`) on 2026-12-21; [ADR 0021](../decisions/0021-tenant-name-characters.md).

| ID | Requirement |
| --- | --- |
| REQ-TEN-001 | Tenant isolation (defined in the glossary): every operation returns only the caller's tenant's rows. An ID that belongs to another tenant is treated as missing (404), in paths, in bodies (`supersedes`, dependency targets) and in filters. |
| REQ-TEN-002 | The tenant comes only from the validated token or the API key's owner. A tenant named in a query parameter, body field or header is ignored. |
| REQ-TEN-003 | The same purl, or the same SBOM bytes, in two tenants gives separate packages and separate SBOM files; neither tenant's responses reveal the other's. |
| REQ-TEN-004 | `tracersaurus tenant create <name>` creates a tenant whose users can then log in. A second create of the same name fails and changes nothing. |
| REQ-TEN-005 | `tenant create` rejects names outside `^[A-Za-z][A-Za-z0-9_-]{1,61}[A-Za-z0-9]$` and ASCII-case variants of the reserved names `demo`, `admin`, `system`, `default`, `public`. Names are compared exactly without normalization. |
