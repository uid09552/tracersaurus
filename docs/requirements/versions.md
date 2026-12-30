# Requirements: service versions and release notes (VER)

* Status: Proposed
* Approver: — (record name and date here on approval)
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))
* Scenarios: [features/versions.feature](features/versions.feature), [features/rollback.feature](features/rollback.feature), [features/rollback-ui.feature](features/rollback-ui.feature)
* Sources: README "Service versions", "Release notes per service version", [ADR 0001](../decisions/0001-domain-model.md) A1 and B1, [glossary](00-glossary.md) section 3, operations `putServiceVersion`, `getServiceVersion`, `updateServiceVersion`, `listServiceVersions`

REQ-VER-001 to REQ-VER-003 are defined in the [glossary](00-glossary.md#3-version-identity-ordering-and-latest-version) with their case tables, which are the unit-test oracle (T4.1). The scenarios here cover them through the API.

| ID | Requirement |
| --- | --- |
| REQ-VER-001 | Version identity (glossary): two version strings name the same service version only if they are exactly equal. |
| REQ-VER-002 | Version order (glossary): `sort=version` and `sort=-version` follow the documented order, with unparseable versions last in both directions. |
| REQ-VER-003 | Latest version (glossary): `latestVersion` of a service is the first version in `-version` order. |
| REQ-VER-004 | `putServiceVersion` is idempotent by `(service, version string)`: the first call creates the version (201), later calls update release notes and tags (200) and never create a second row. |
| REQ-VER-005 | A version string outside the glossary rule (1 to 128 characters, starting with an ASCII letter or digit, then letters, digits and `. _ + ~ -`) gets 422 and creates nothing. |
| REQ-VER-006 | A service version's release time (`releasedAt`) is the actual time of its newest live `released` event at the project's release-of-record stage; without one it has no release time. Each stage status shows the stage's requirement, state, planned date and actual time. Approved by the user, 2026-12-26. |
| REQ-VER-007 | Release notes are Markdown. The UI renders them sanitized: scripts, event handlers and `javascript:` links in release notes are never executed. |
| REQ-VER-009 | `registerRelease` registers a service version by project, service name and version in one call. A missing service or version is created; release notes and tags are optional. A refused call stores nothing. Approved by uid09552, 2026-12-26 (with REQ-VER-010 and REQ-VER-011). |
| REQ-VER-010 | With a stage, the same call records a release, or a plan when `kind` is `planned`. A release without a date is recorded now. A release with a date after today (UTC) and a plan without a date get 422. |
| REQ-VER-011 | Repeating a `registerRelease` call records no second event unless the version was rolled back in between, also when two run at once. A stage already released on another date gets 409. Approved by the user, 2026-12-26. |
| REQ-VER-012 | When a service has a version rule, a new version that does not follow it gets 422 and nothing is stored. Existing versions are not checked and stay usable. |
| REQ-VER-013 | `registerRelease` without a date on a stage the version was rolled back from records a new release. A call with the date of any live release records nothing. A call with an earlier date whose midnight (UTC) is after the rollback records a release at that time. Approved by the user, 2026-12-26. |
| REQ-VER-014 | The version page offers "Roll back" and "Release again" to a `user`; a `viewer` sees the state only. Approved by the user, 2026-12-26. |
| REQ-VER-015 | The versions table of a service has one column per active stage, showing published (with date), planned (with date), skipped, rolled back or nothing. Approved by the user, 2026-12-30. |
| REQ-VER-016 | A `user` gets "Release to ‹stage›" on a version that is not withdrawn, for its first stage that is neither published nor skipped. It opens the plan-or-release form with that stage chosen; nothing is recorded until saved. Approved by the user, 2026-12-30. |
| REQ-VER-017 | A row of the versions table opens in place with the version's release notes, components, SBOMs, users ("Used by") and a link to its page. Approved by the user, 2026-12-30. |
