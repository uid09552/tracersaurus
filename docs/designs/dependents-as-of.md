# Design: which services contained a package on a past date (#289)

Status: **awaiting approval.** New optional parameter; without it nothing changes. No migration.

## API

`listPackageDependents` takes `asOf` (date-time), with the meaning of `getStagingBoard`: published at that time, by the events as corrected today (`stage_publications`, ADR 0024).

1. `asOf` needs `stageId`; without it 422. "Published" only means something for a stage.
2. A version is listed when it was released to the stage at or before `asOf` and not rolled back at or before `asOf`.
3. Archived versions, services and stages count if they were published then; `includeArchived` has no effect (as on the board). `releasedAt` and `stages` of each item are as of `asOf`.
4. The dependencies are the **current** ones of each version: manual links and the current SBOM, also if added or uploaded after the date. What was recorded on that day is not reconstructed. The description, the answer (`asOf` is repeated) and the UI say so.
5. A `cursor` carries its `asOf`; with another, 400.
6. The contract gains the 422 answer, which this operation does not declare today.

The MCP tool `list_package_dependents` takes the same parameter. UI: a date field next to the stage filter on the package page, meaning the end of that day (UTC), kept in the URL.

Not included: the same for dependents of a service version.

## Requirements

| ID | Requirement |
| --- | --- |
| REQ-PKG-011 | With `asOf` and `stageId`, `listPackageDependents` lists the versions that contain the package and were published to the stage at that time. `asOf` without `stageId` gets 422. |
| REQ-PKG-012 | The package page filters its dependents by a past date, kept in the URL, and says that current SBOMs are used. |

Scenarios: released before and after the date; rolled back before and after it; archived since; `asOf` without stage (422); malformed (400); another tenant.

Tests also: cross-tenant, and a time limit in the scale test.
