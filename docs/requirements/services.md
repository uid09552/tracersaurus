# Requirements: services and stage rules (SVC)

* Status: Proposed
* Approver: — (record name and date here on approval)
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))
* Scenarios: [features/services.feature](features/services.feature)
* Sources: README "Services", "Stage rules per service", "Tags", [ADR 0001](../decisions/0001-domain-model.md) F2, [glossary](00-glossary.md) (Service, Tag, Stage rule), operations `createService`, `getService`, `updateService`, `listServices`, `getStageRules`, `setStageRules`

| ID | Requirement |
| --- | --- |
| REQ-SVC-001 | A `user` registers a service in a project with a name, optional description, tags and an optional service purl (201). The service purl is normalized (REQ-PURL-001) and must not carry a version (422). |
| REQ-SVC-002 | Service names are unique within a project (409). The same name in another project is allowed. |
| REQ-SVC-003 | `listServices` filters by name substring (`q`), exact name and tags (`key` or `key:value`, all must match). Archived services are left out. |
| REQ-SVC-004 | Tags follow the glossary: lowercase keys, values up to 256 characters, at most 50 per item; anything else gets 422. |
| REQ-SVC-005 | `getStageRules` returns one rule per active stage. A stage without a stored rule is `optional`. |
| REQ-SVC-006 | `setStageRules` replaces the service's rules. A stage of another project, or an unknown requirement value, gets 422. |
| REQ-SVC-008 | A service may have a version rule: SemVer 2.0.0, or a regular expression of 1 to 200 characters that must match the whole version. It is set when the service is created or changed, and removed with `none`. A pattern that cannot be used gets 422. Approved by the user, 2026-12-26 (with REQ-VER-012). |
| REQ-SVC-007 | The service page shows curl commands for this service: register a release or a plan in one call, list, add, update and get a version, record a release, upload an SBOM, archive and restore a version. Each sends the API key from a placeholder in the `X-API-Key` header and can be copied. |
| REQ-SVC-009 | The Services list shows one compact line per service: name with description, project, latest version, the version now in each stage, and tags as chips. A tag that is an `http(s)` address is a link; choosing another tag filters the list by it. A `user` can edit and delete. There are no purl or creation date columns; the text filter still searches the purl. (Approved by the user, 2026-12-30.) |
| REQ-SVC-010 | The head of the service page shows name, description and tags. Below it are the tabs Versions (opens first), Settings (details, tags, stage rules, API snippets) and History. The open tab is kept in the address. (Approved by the user, 2026-12-30.) |
