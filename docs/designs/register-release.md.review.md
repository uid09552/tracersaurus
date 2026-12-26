# Review of register-release.md

Two fresh-context reviewers, 2026-12-26 (codebase and readiness; design and security). Evidence, not approval. The design was revised afterwards; it was not reviewed again.

| Rank | Finding | Result |
| --- | --- | --- |
| Blocker | A `kind` guessed from the date lets a repeated plan job record a release that never happened | `kind` defaults to `released`; a later date needs `planned` |
| Blocker | "A refused call stores nothing" is false with separate transactions | One transaction |
| Blocker | Identical calls at once: the existing event rules give 409 or two plans | Decided under the version's lock |
| Major | Skipped, released and planned stages not fully covered | Table in rule 2 |
| Major | Archived services cannot be found by name today; the archived rule is new | New lookup; stated in rule 4 |
| Major | A job sending its own date gets 409 the next day | Own problem type; advice to leave out `date` |
| Major | The answer does not say whether an event was recorded | Not added: the answer shows each stage's state and time; redeployments are documented |
| Major | The pasted example would record a real release; the panel lacks the names; quoting unspecified | `<version>` placeholder, project ID, quoting rules |
| Nit | A case-only typo creates a second service | Documented, not refused |
| Nit | Error pointers, `allowed`, REQ-VER-008 label, missing scenarios, MCP entry | Fixed |
