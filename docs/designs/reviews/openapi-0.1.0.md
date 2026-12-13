# Review report: API contract 0.1.0 (T0.6)

Contract: `api/openapi.yaml`, version `0.1.0`, 41 operations. Approved by the project owner in the session that applied it (G1).

## How the contract was reviewed

| Step | Result |
| --- | --- |
| Goldfish review of the T0.6a revisions (items 1 to 8) | Findings fixed before approval; report: [openapi-0.1.0-revisions.review.md](../openapi-0.1.0-revisions.review.md) |
| ADR 0001 follow-ups 9 to 16 (Goldfish-reviewed with the ADR: [0001-domain-model.md.review.md](../../decisions/0001-domain-model.md.review.md)) | Applied after approval; proposal: [openapi-0.1.0-adr1-followups.md](../openapi-0.1.0-adr1-followups.md) |
| Spectral `spectral:oas` | 0 errors, 26 warnings (`info-contact`, `operation-description`: style only, not suppressed). One error found and fixed: the `/me` example lacked `authMethod` and `devMode` |
| Structure | YAML parses; every operation has `x-roles` and `429`; no broken `$ref` |
| `make verify` | Exit 0 (cross-tenant harness has a fixture for every `operationId`) |

No new Goldfish pass ran on the combined contract after items 9 to 16; those items were reviewed as part of ADR 0001.

## Left open on purpose

* Glossary contract gaps 17 to 25 (`docs/requirements/00-glossary.md`): not in 0.1.0. Changing them later in a way that breaks clients needs a new major version, so decide before the first client ships.
* Owner questions listed in [openapi-0.1.0-revisions.md](../openapi-0.1.0-revisions.md).
* Follow-ups outside the contract: gateway CORS must expose `ETag` and allow `If-Match`; a written reason for the missing `download_sbom` MCP tool (T8b).
