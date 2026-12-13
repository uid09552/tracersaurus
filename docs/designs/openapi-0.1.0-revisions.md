# Proposal: API revisions before 0.1.0 (task T0.6a)

Status: **awaiting approval**. Nothing in `api/` is changed by this proposal. The exact change is the diff [openapi-0.1.0-revisions.patch](openapi-0.1.0-revisions.patch) (`git apply` it to `api/openapi.yaml` once approved). The MCP tool table in [auth-rbac-mcp.md](auth-rbac-mcp.md) section 7 is already updated to match; if an item is declined, the matching rows go too.

The gaps come from the traceability check of the draft against the README features. Each item says what the UI or a pipeline cannot do today and what the diff adds.

| # | Gap | Change |
| --- | --- | --- |
| 1 | The tree view cannot expand a package node in the context of one service version (a package can appear under several). | `listDependencies` gets `parentPackageId`: the dependencies of that package as recorded for this version. 404 if it is not part of this version's tree. |
| 2 | No impact analysis between services: "who depends on this version". | New `GET /service-versions/{id}/dependents` (`listServiceVersionDependents`), same shape and filters as `listPackageDependents` (`transitive`, `projectId`, `stageId`). MCP tool `find_service_dependents`. |
| 3 | The table view can filter on service, project, stage, state, but not on version, lateness or text. | `getSchedule` gets `version` (exact), `late` (boolean) and `q` (substring on service, project, version, stage name). |
| 4 | Autocomplete for labels and tag keys has no source. | New `GET /labels` and `GET /tag-keys` (prefix `q`, alphabetical, with a usage count; `scope` for tag keys: services, serviceVersions, packages). MCP tools `list_labels`, `list_tag_keys`. |
| 5 | Two people editing the same resource overwrite each other (guardrail: "Concurrent edits use ETag and If-Match once the spec has them"). | Single-resource reads (`getProject`, `getService`, `getServiceVersion`, `getStageRules`, `getPackage`) return `ETag`. `updateProject`, `updateService`, `updateServiceVersion`, `updatePackageTags` and `setStageRules` **require** `If-Match` (stale: 412, missing: 428) and return the new `ETag`. `putServiceVersion` (the pipeline upsert) accepts `If-Match` but does not require it, so a pipeline stays idempotent. MCP update tools take an `etag` argument. |
| 6 | A version released by mistake cannot be withdrawn without deleting history. | `ServiceVersion.archived`; `updateServiceVersion` accepts `archived` (new schema `ServiceVersionUpdate`). Archived versions are left out of version lists, the staging board, the schedule and both dependents lists unless `includeArchived=true`; they stay readable by ID with history, SBOMs and dependencies. `putServiceVersion` on an archived version is 409. |
| 7 | The spec does not say what is outside it. | The description names `/healthz`, `/readyz`, `/metrics` and `/mcp` as outside the contract. |
| 8 | Tenant provisioning. | No endpoint ([ADR 0015](../decisions/0015-tenant-provisioning.md)); the description says so. |

## Decisions made in the diff, to confirm

* **`updateStage` and `reorderStages` stay without `If-Match`.** There is no single-stage read to take an `ETag` from, stage changes are append-only and audited, and a reorder must list every active stage, so a concurrent change to the set is already a 422. Adding an `etag` per stage to lists is possible later without breaking clients.
* **`putServiceVersion` does not require `If-Match`**, for the reason in item 5. The cost: a pipeline can overwrite a person's release-note edit. Release notes written by a person should be changed with `PATCH`.
* **Archived versions are hidden by default** (`includeArchived`, default false), the same as for stages. Archiving is not the same as hiding a service: the service and its other versions are unaffected.
* **Labels exist only on projects**, so `GET /labels` lists project labels. Tags exist on services, versions and packages, hence `scope`.
* **The role of every new operation is `viewer, user`** (reads). Updates keep `user`. The generated role matrix picks them up from `x-roles`.

## Not in this diff (follow-ups when implementing)

* Requirements and scenarios (`docs/requirements/`, a protected path) for ETag, archiving and the new reads: proposed with the tasks that implement them (T2.x to T4.x), each needing approval.
* The gateway must expose `ETag` to browsers and allow `If-Match` (CORS in `deploy/apisix/apisix.yaml`); the UI client generation (T1.10) sends the header.
* `docs/guardrails/api-guidelines.md` line 31 says "once the spec has them"; it can drop that clause after approval (protected path).
* `info.version` stays `0.1.0-draft`: the bump to `0.1.0` and removal of the DRAFT notice belong to T0.6, after the full review.

## Checks run

The patched file parses, has 41 operations, every operation has `x-roles`, and every `$ref` resolves. Spectral and `oasdiff` are not available in this sandbox (T1.7 adds them to CI).
