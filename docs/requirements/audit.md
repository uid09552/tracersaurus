# Requirements: change history and audit log (AUD)

* Status: Proposed. Requested by uid09552 ("an audit view so that all changes are seen, per version or per service").
* Decision: [ADR 0023](../decisions/0023-change-history.md). Scenarios: [features/audit.feature](features/audit.feature).

| ID | Requirement |
| --- | --- |
| REQ-AUD-001 | Every change to a project, stage, service, stage rule, version, stage date, release train, train member, milestone, dependency, SBOM and sprint is recorded with the time, the person or API key, and the old and new values. |
| REQ-AUD-002 | Overwriting a version and moving a date show the value before and after. A corrected stage date shows the date it replaces and the reason. |
| REQ-AUD-003 | The menu leads to the audit log: all changes of the tenant, newest first, searchable by text (record, person, value), kind of record and days. |
| REQ-AUD-004 | The service page shows the changes of that service and its versions; the version page shows the changes of that version. |
| REQ-AUD-005 | The history can only be read. `user` and `viewer` of the tenant see it (REST `listChanges`, MCP `list_changes`); another tenant sees none of it. |
| REQ-AUD-006 | Deleting a project for good removes its history; one entry with who deleted it stays. |
| REQ-AUD-007 | Changes made before this feature was installed are not in the history. API keys and users are not part of it, nor are the dependencies read from an SBOM (the upload is). |
| REQ-AUD-008 | An operator can set one retention period of 30 to 36500 days for the change history. Older entries are removed, except the record of a permanent project deletion. Without the setting everything is kept. Approved by uid09552, 2026-12-25 ([ADR 0027](../decisions/0027-change-history-retention.md)). |
