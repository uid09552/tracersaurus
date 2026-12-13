# OpenAPI 0.1.0: ADR 0001 follow-ups 9 to 16 (proposal)

Status: proposal for T0.6 (#10). Needs approval under G1 before `api/openapi.yaml` changes.
The diff is [openapi-0.1.0-adr1-followups.patch](openapi-0.1.0-adr1-followups.patch) (against `main` after T0.6a).

ADR 0001 (Accepted) lists contract follow-ups 9 to 16. T0.6a covered only the first eight items, so these are
not in the contract yet. Freezing `0.1.0` first would make each of them a breaking change later.

| # | Change in the patch |
| --- | --- |
| 9 | `Package`, `PackageRef`, graph nodes: `purl` optional; new required `key` (`PackageKey`) and `purlMissing` (REQ-PURL-002: `nopurl:<type>/<name>@<version>` fallback) |
| 10 | `getStageRules`: stages without a stored rule are optional (was mandatory) |
| 11 | `updateStage`: retroactive effect of moving the flag, 409 when archiving the flagged stage; `audit` on `Stage` |
| 12 | derived `releasedAt` on `ServiceVersion` and `Dependent` (omitted when none) |
| 13 | `transitive` default `false` on `listPackageDependents` and `listServiceVersionDependents` |
| 14 | `requirementAtEvent` on `StageEvent` |
| 15 | `uploadSbom`: re-upload of an earlier revision creates a new current revision (202) |
| 16 | `recordStageEvent`: 409 and 422 cases written out (REQ-EVT-003, 005, 006) |

Also: the `/me` example gets the required `authMethod` and `devMode` (Spectral `oas3-valid-media-example` error).

Open points for the owner:

* Item 13 also changes `listServiceVersionDependents` (added in T0.6a, default was `true`). The ADR names only `listPackageDependents`; I changed both for consistency. Say if only the package one should change.
* Glossary gaps 17 to 25 ("Contract gaps", `00-glossary.md`) are not in this patch. They are separate proposals, some of which change field names (17, 23). Decide which belong in 0.1.0.
* `searchPackages` `sort=version` (gap 22) is untouched.

Checks run: patch applies to a copy, YAML parses (29 paths), Spectral `spectral:oas` 0 errors (26 style warnings, as before). `api/` is not modified.

## Freeze (second step)

[openapi-0.1.0-freeze.patch](openapi-0.1.0-freeze.patch) applies on top of the follow-ups patch: `info.version` becomes
`0.1.0`, the DRAFT notice becomes an approved-version notice, "this draft" becomes "this contract".
Apply order: follow-ups patch, then freeze patch. Each needs its own approval.
