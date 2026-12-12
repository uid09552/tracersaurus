# Requirements: SBOM upload and parsing (SBOM)

* Status: Proposed
* Approver: — (record name and date here on approval)
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))
* Scenarios: [features/sboms.feature](features/sboms.feature)
* Sources: README "SBOM per service version", [ADR 0001](../decisions/0001-domain-model.md) D1, [ADR 0005](../decisions/0005-sbom-parsing.md) (proposed), [glossary](00-glossary.md) (SBOM, SBOM file, SBOM revision, Current revision), operations `uploadSbom`, `listSboms`, `getSbom`, `downloadSbom`

Where ADR 0001 and the draft contract differ (re-upload of an earlier revision), these requirements follow ADR 0001; the contract follow-up is T0.6a item 15.

| ID | Requirement |
| --- | --- |
| REQ-SBOM-001 | A `user` uploads a CycloneDX JSON (1.4 to 1.6) or SPDX JSON (2.2, 2.3) file for a service version. A new file is stored unchanged and adds a revision with status `pending` (202). When parsing succeeds the revision is `parsed`, gets its component count and becomes current. |
| REQ-SBOM-002 | Uploading the bytes of the current revision again changes nothing and returns that revision (200). |
| REQ-SBOM-003 | Uploading the bytes of an earlier revision adds a new revision that points to the stored file and is current at once. |
| REQ-SBOM-004 | A file that fails to parse gives a `failed` revision with an `error`, writes no dependencies, and leaves the previous revision current. |
| REQ-SBOM-005 | A file over the size limit gets 413, a content type other than JSON gets 415, and a document of an unsupported format or spec version gets 422. Nothing is stored. |
| REQ-SBOM-006 | `downloadSbom` returns the stored bytes unchanged; `getSbom` shows the SHA-256, size, format, spec version, status and uploader. |
| REQ-SBOM-007 | Hostile input (nesting deeper than the limit, too many components, over-long strings) gives a `failed` revision with a typed error; the worker keeps running. |
| REQ-SBOM-008 | The UI uploads a file with progress, shows the result summary (status and component count) and lists the revisions with download links. |
