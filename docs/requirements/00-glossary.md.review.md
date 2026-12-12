# Goldfish review: 00-glossary.md (draft 1)

Six fresh-context reviewers: zoom-out, comprehension, inventive, design, readiness, codebase. This report is evidence for a person's decision, not approval.

The readiness reviewer recomputed all 33 rows of the draft-1 version table and found none wrong. Finding numbers refer to draft 1; the accepted document is draft 2.

## Blockers

| # | Finding | Source | Kind | Proposed handling |
| --- | --- | --- | --- | --- |
| B1 | Transitive edges are not scoped. A package reached through SBOM revision R must be expanded only through R's edges, or answers mix in other services' SBOMs. Say whether manual packages have children (proposal: none) and whether a package matched to a service purl continues into that version's dependencies. | design, comprehension | Fix | State revision scoping. Manual packages have no children. Crossing into a matched service version is decision Q5. |
| B2 | Rule 7 does not say to decode first, so `%40` becomes `%2540`, and `%2f`/`%2F` give two keys. Malformed `%`, `%00`, control characters and non-UTF-8 are not covered. | comprehension, design, readiness | Fix | Decode, validate, then re-encode with uppercase hex. Reject malformed escapes, NUL, control characters and non-UTF-8. |
| B3 | Unparseable versions rank highest, so `nightly` heads every newest-first list and `latestVersion` needs a special case. | zoom-out, inventive, readiness, design | Decision | Decision Q1. |
| B4 | Following the purl spec, golang lowercasing merges case-distinct Go modules (`Sirupsen`/`sirupsen`). | inventive | Decision | Decision Q2. |
| B5 | §6 Q1 sample uses `GET /services/{id}/versions/3.4.0`, which the contract does not have (only PUT). No lookup by version string exists. | codebase | Fix + gap | Use `listServiceVersions` and add contract gap 20: a GET by version string or a `version` filter. |
| B6 | §6 sample `createdBy` has `name`; `Actor` requires `kind`, `id`, `displayName`. | codebase | Fix | Correct the sample. |
| B7 | API key `expiresAt` is required (at most 365 days), not optional. | codebase | Fix | Correct. Define `revokedAt`. |

## Major

| # | Finding | Source | Kind | Proposed handling |
| --- | --- | --- | --- | --- |
| M1 | Latest version has no ID, no tiebreak (`1.2` vs `1.2.0`) and no pre-release rule. | all six | Fix + decision | Own ID (REQ-VER-003 in draft 2) with a case table. Ties go by total order. Pre-releases are decision Q3. |
| M2 | Contract `Purl` pattern `^pkg:[a-z][a-z0-9.+-]*/` rejects cases 1 and 6 before normalization for manual and service purls. | zoom-out, readiness, codebase | Fix | Those rules apply to SBOM input; API input gets 422 from the schema. State it. |
| M3 | Hand-written per-type purl rules will drift from the spec and miss types (composer, hex, bitbucket). | zoom-out, design | Fix | Defer type rules to the T6.1 library and the purl-spec type definitions. Keep only project decisions and the test table. |
| M4 | Package key includes qualifiers and subpath, so `lodash@4.17.21?package-id=…` and plain `lodash@4.17.21` are two packages. | design, comprehension | Decision | Decision Q4. |
| M5 | 1,000-character limit: before or after normalization? | design, comprehension, codebase | Fix | Apply to the normalized output. |
| M6 | Missing reject cases: over 1,000 characters, missing type, empty segment, namespace on nuget/cargo/oci, missing namespace on maven/deb, service purl with a version, manual dependency purl without a version, and the fallback for a rejected SBOM purl. | zoom-out, readiness, design | Fix | Add rows. |
| M7 | Version cases missing: `+` before `-`, empty build metadata `1.2.0+`, `v` with pre-release, `rc-1` vs `rc.1`, `rc.01`, `rc` vs `rc1`, `1a` vs `1`. Step 4 does not state the prefix rule for non-numeric identifiers; "letters and digits" is not said to be ASCII. | readiness, comprehension, design | Fix | Add the rows. State ASCII, byte order and prefix-first. `1.2.0+` is parseable (build metadata never validated). |
| M8 | Sort key for `sort=version` with cursor pagination must be stored and indexable, independent of locale; numbers are compared as strings (row 11 overflows u64). | design | Fix | State it as a constraint for T1.x. The encoding (length-prefixed digits, `COLLATE "C"`) goes to the implementation task. |
| M9 | "At most one live `released` per stage" cannot be a unique index on derived state. Cross-project and cross-version references are not prevented by tenant-only foreign keys. | design | Follow-up | Out of scope for the glossary. Record as migration-design notes for T1.x (composite foreign keys, a `superseded` flag). |
| M10 | Auth tables: uniqueness of `(tenant_id, subject)` and key hashes; the one lookup that runs before the tenant is known; Idempotency-Key scope. | design, comprehension | Follow-up | Belongs to the auth design. State Idempotency-Key scope as the contract gives it, otherwise a gap. |
| M11 | No security.md coverage or tenant-isolation test. | design | Fix | Add a short security section: per-tenant package keys (same purl in two tenants gives two rows), parser bounds, graph caps, untrusted text in MCP output. |
| M12 | "Late" omits "or it was released after the planned date" (contract `ScheduleEntry.late`). | codebase, comprehension | Fix | Align with the contract. |
| M13 | `Audit` has no `updatedBy`; `ApiKey` carries `createdAt`/`createdBy` directly. | codebase | Fix | Correct. |
| M14 | Rule 7 encodes `+` in versions, contradicting "`+` open". | codebase | Fix | Settled by B2: `+` is encoded as `%2B`, as the purl spec's encode set implies. Remove "open". |
| M15 | Contract names missing: `Sbom`/`sbomId`/`currentSbomId` mean SBOM revision; `hasChildren`, `dependentCount`, `rootId`, `maxNodes`, `trsk_`, `X-API-Key` and others are undefined. | codebase | Fix | Add one line each. |
| M16 | README terms: "product", "staging view", "release calendar"; README line 21 "A release is made of service versions" contradicts line 38. | codebase | Fix + gap | Define them. Add README gap 21. |
| M17 | Staging-board "newest" and "earliest": by `actualAt` or version order? Tiebreak? | readiness, comprehension, design | Fix | Newest by `actualAt`, then version total order. |
| M18 | API could report order-equivalent versions on create, instead of an optional UI warning with no ID. | inventive, zoom-out, readiness | Decision | Decision Q6. |
| M19 | Fallback key `nopurl:<type>/<name>@<version>` is ambiguous when names contain `/` or `@`, and can exceed the btree row limit. | design | Fix | Percent-encode each part. Index a hash of the key. |
| M20 | REQ-VER-003 and REQ-PURL-002 should be test oracles of REQ-VER-002 and REQ-PURL-001, not separate requirements. State the table format for the parser test. | zoom-out, readiness | Fix | Done: the tables are oracles of REQ-VER-001/002 and REQ-PURL-001/002; REQ-PURL-002 now names the package key rule. State the column order and the path the test reads. |
| M21 | "Specification document" is not a listed G10 exemption. | zoom-out | Fix | Phrase it as ADR 0001 does. |

## Nits (all to be fixed)

- "Live manual dependency" should be "existing manual dependency".
- pypi is missing from rule 2's list.
- Leading and trailing `/` are stripped before the empty-segment check.
- Rejecting `.`/`..` in a subpath is a deliberate deviation from the spec, which discards them; mark it.
- The line 209 fallback rule goes beyond ADR E1; mark it as new.
- §6 samples are illustrative, not an oracle; IDs are placeholders.
- Tenant: "every row" excludes the TENANT row.
- Label pattern; Idempotency-Key 8–128 characters; effective role is the lower of the key's and owner's; Problem fields; `STAGE_EVENT` columns from ADR follow-up 14; the 20-stage cap and archived stages.
- `listPackages`/`searchPackages sort=version` is undefined for opaque package versions (contract gap 22).
- Normalize the `searchPackages` purl parameter.
- Mention the T6.1 test runs the table through the chosen `packageurl` library.

## Decisions by max rgbg (2026-12-12)

- Q1 Unparseable versions: last in both sort directions. Latest version = first row of `-version`.
- Q2 golang: lowercase the host only and keep the path's case (deviation from the spec). The purl as given is kept.
- Q3 Pre-releases count for the latest version.
- Q4 Package key without qualifiers. Qualifiers are kept on the SBOM dependency.
- Q5 (stated in the draft-2 summary and approved with it): a package matched to a service version continues into that version's dependencies.
- Q6 (stated in the draft-2 summary and approved with it): reporting look-alike versions is proposed as contract gap 25, not decided here.

Draft 2 was approved by max rgbg on 2026-12-12. All blockers and majors were addressed in it, except M9 and M10, which are recorded as constraints for the migration and auth tasks.

## Rejected

- Lowercase npm names (readiness M6): rejected. The purl spec says npm names are case-sensitive; the draft follows it. The readiness reviewer could not check the spec.
- Compare build metadata numerically (inventive nit): rejected. Build metadata stays ignored except in the byte-wise tiebreak; that is simpler and deterministic.
