# Goldfish review: API revisions before 0.1.0 (T0.6a)

Three fresh-context reviewers read the proposal, the diff and the patched contract: API conformance, security and tenancy, implementation readiness. Their findings are evidence for a person's decision, not approval. Status of each is in the right column.

| Lens | Finding | Status |
| --- | --- | --- |
| Security (blocker) | ETag not bound to tenant and resource; order of 404, 428, 412 undefined (existence oracle); `If-Match: *` would bypass | Fixed: opaque strong validator bound to tenant and resource, 404 first, `*` and weak values 400 |
| Security (blocker) | Dependents are recursive with no caps and no `truncated` | Fixed: depth 10, 10000 nodes, `truncated`, cycles followed once |
| Security (major) | `q` on the schedule is an unescaped wildcard scan | Fixed: literal match, `minLength: 2`; the index plan is for the implementing task |
| Security (major) | Archived versions vanish from impact analysis; 409 only on one operation; restore not audited | Fixed: `archivedHidden`, 409 on stage events, SBOMs and dependency changes, restore audited |
| Security (major) | Optional `If-Match` on the pipeline `PUT`; `PUT` must not restore | Fixed in the description (no restore; 412 before 409); a pipeline can still overwrite release notes: owner decision 6 |
| Security (major) | Invisible filter IDs could be told apart by status code | Fixed: one rule, empty page or 404, never 422 |
| Security (major) | MCP `etag` could be defaulted or retried blindly | Fixed in the design: never invented, 428 if missing, re-read and show the change after 412 |
| Security (nit) | 429 and 403 missing; aggregates and cursor binding; ETag pattern | Fixed: 429 on all operations (403 cannot occur: both roles may read), tenant-wide aggregates stated, signed cursors, patterns |
| Conformance (major) | Staging board had no `includeArchived`; 409 and 400 gaps; ETag scope; no ETag on 201; 429 only on two operations | Fixed |
| Conformance (major) | `getSchedule` 400 against 422 | Fixed |
| Conformance (major) | No `download_sbom` MCP tool and no written reason | Open, pre-existing: decide in T8b (the tool table must name a reason) |
| Conformance (nit) | Anonymous page items, duplicated key pattern, examples, `maxLength` of cursors | Fixed |
| Readiness (blocker) | `latestVersion` and the board with an archived newest version; no way to see a version is archived | Fixed: `latestVersion` skips archived, `archived` on references and schedule entries |
| Readiness (blocker) | `late` undefined | Fixed: defined in UTC, required |
| Readiness (major) | Semantics of `parentPackageId`, dependents (direct, once, shortest path, order), labels (collation, counts) | Fixed in the descriptions |
| Readiness (major) | Contract cannot serve work-item links, tenant-wide service lookup, version lookup by string, separate schedule date ranges | Open: owner decisions 1 to 4 in the proposal |
| Readiness (nit) | Generated client must send the required header; operation count before and after | Count stated (38, 41); client check belongs to T1.10 |
