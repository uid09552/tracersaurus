# Goldfish review: ADR 0001 draft (domain model)

Reviewers (fresh context, file paths only): design, codebase details, zoom-out, comprehension, implementation readiness, structure, inventive catalyst, style. All eight completed. This report is evidence for a person's decision, not approval.

Verdict of all reviewers: **not ready for approval** as drafted.

## Blockers

| # | Finding | Raised by | Resolution |
| --- | --- | --- | --- |
| B1 | Status is `Proposed` (README: "nothing decided"), but the body reads as settled ("Decision", "Invariants agents may not change"). An agent could build on it before approval. | structure, comprehension, design, readiness, zoom-out, codebase | **Fix:** rename the section to "Recommendation", set "Decision: pending approval", add an "Awaiting approval" line naming the behavior changes (G2) and tenancy invariants (G7) |
| B2 | Immutability covers stage events and SBOM bytes only. `removeDependency` hard-deletes manual edges and a new SBOM revision replaces the old edge set, so "what was in 3.4" can change without a trace (brief blocker 8, security.md A08). | inventive, codebase | **Ask the person** (product decision): append-only manual links, or a stated exception |
| B3 | "Contains" is defined as direct, but `listPackageDependents` defaults to `transitive: true`; no release-of-record time on `StageStatus`/`Dependent`, so questions 1 and 3 are not one query. | zoom-out, design, readiness, codebase | **Fix:** question 3 = `transitive=false` (direct) by default answer; follow-up: derived `releasedAt` on `ServiceVersion` and `Dependent` |
| B4 | C1 has no derivation algorithm: superseding a superseded event, two events superseding one, cross-kind and cross-stage supersedes, retracting a release, re-plans, concurrency. | readiness, design, comprehension | **Fix:** precedence rule per kind, supersede rules, unique constraints and a race test |
| B5 | With F2 the release-of-record stage may be skipped or never released; nothing says what "released" returns, and archiving the flagged stage is undefined. | readiness, comprehension | **Ask the person:** may the release-of-record stage be optional? Fix the rest: time omitted when absent, archiving the flagged stage rejected (409) |
| B6 | SHA-256 dedupe scope not stated; a global check would leak another tenant's upload. | comprehension, readiness | **Fix:** files deduplicated per tenant, never across tenants, with a cross-tenant test |
| B7 | Package-to-package edges (needed for transitive lookups, the graph, `parentPackageId`) are undefined; tenant-wide package rows would let two SBOMs pollute each other's trees. | design | **Fix:** package edges are scoped to the SBOM revision that asserts them, derived and rebuildable |

## Major

| # | Finding | Raised by | Resolution |
| --- | --- | --- | --- |
| M1 | Moving the release-of-record flag rewrites every historical answer; "audited" has no mechanism (`Stage` has no audit field). | inventive, design, zoom-out, comprehension, codebase | **Ask the person** (flag moves as events with effective time, or accept retroactive change); "as of" queries stay in "Later" |
| M2 | F2 (optional default) fails open (security.md A10); a forgotten rule looks like a deliberate skip; past skips become invalid in hindsight when rules change. tasks.md T0.2 and T3.3 still say mandatory. | zoom-out, design, inventive, codebase | **Kept (the person decided F2).** Mitigation: record the rule in force on each `skipped` event; follow-ups for T0.2 and T3.3 rows; concern restated at approval |
| M3 | SBOM "current" undefined while pending or failed; re-uploading an older revision's bytes cannot make it current. | design, readiness, inventive | **Fix:** current = latest successfully parsed revision; re-uploading the bytes of a non-current revision adds a revision on the stored file and makes it current |
| M4 | Fallback key `name@version` collides across ecosystems, with scoped names, and with real purls (an SBOM name `pkg:npm/foo`). | design, readiness, zoom-out, codebase, comprehension | **Fix:** `nopurl:` prefix plus type, length and character limits; uniqueness includes the no-purl flag; intended split from later purl-keyed rows stated |
| M5 | Invariant 2 freezes roles owned by ADR (b) and the unapproved auth design (T0.7a). | zoom-out, design, codebase | **Fix:** replace with a pointer to ADR (b) |
| M6 | Tenant isolation stated but not tied to tests: cross-tenant references (`supersedes`, dependency targets), FK checks bypassing RLS, same purl in two tenants. | design, comprehension, readiness | **Fix:** composite `(tenant_id, id)` foreign keys; list the tests |
| M7 | No security.md item-by-item answers (A01, A06, A08, A09, A10, MCP free text, VEX ignored, tenant deletion vs append-only). | design, readiness, codebase, zoom-out | **Fix:** security table in Consequences |
| M8 | No requirement IDs or scenarios and no exemption (G10). | zoom-out, codebase, design | **Fix:** exemption line listing the rules T0.4 turns into requirements |
| M9 | Question 3 covers packages only; service-version dependents (T0.6a item 2) not named. | codebase, comprehension, zoom-out | **Fix:** name it |
| M10 | Structure: Terms as an extra H2; follow-ups and E3 reasoning misplaced; uneven pros and cons; thin migration section. | structure | **Fix:** restructure to the template |
| M11 | "Released" means both an event kind and the derived answer; term drift ("version", "date", "edges"). | comprehension, style | **Fix:** "release time" for the derived value; consistent terms |
| M12 | A project-level "release 3.4" has no answer and README/DESIGN.md use "Release". | zoom-out, inventive | **Fix:** "Release" as an alias in Terms; note simple future paths (version tags, an aggregate service) without deciding them |

## Nits (accepted unless noted)

Retention cited as T9.3 (wrong task; retention is in "Later"); new follow-ups numbered as T0.6a items 9 and on; dev-mode `demo` tenant noted under invariant 1; `purlMissing` dropped (omitted `purl` says it) — **rejected**: an explicit flag is easier to filter on and the key alone does not say why; breaking-change note on making `purl` optional; spell out SBOM and purl; link task IDs; redeploy as a future separate event kind; manual and SBOM edges to the same target are two rows; drift tag (`both`, `manualOnly`, `sbomOnly`) — **deferred** to T0.6a as an option, not decided here; aggregate service kind for product releases — **deferred**, recorded as a future path only.

## Needs a person

1. B2: are manual dependency links append-only?
2. B5: is the release-of-record stage always mandatory?
3. M1: are release-of-record moves recorded as events with an effective time?

## Resolution (draft 2)

Answers from the person: manual links may be hard-deleted (G2); the release-of-record stage follows the rules (can be skipped); flag moves change past answers. The draft records each as a stated exception.

* Fixed: B1 (Recommendation plus "Decision: pending approval" and an approval banner), B3, B4, B5 (as the person chose: no release time when skipped; archiving the flagged stage is 409), B6, B7, M3 to M11, and the accepted nits.
* Kept by the person's choice: F2 (M2, mitigated by `requirementAtEvent` and the T0.2 and T3.3 follow-ups), G2 (B2), retroactive flag moves (M1).
* Rejected: dropping `purlMissing` (an explicit flag is easier to filter on).
* Deferred: the edge drift tag (T0.6a may consider it); an aggregate service or version tag for product releases (future path only); "as of" queries (stay under "Later").
* Not re-reviewed: draft 2 has not had a second Goldfish pass.

## Outcome

max rgbg approved draft 2 on 2026-12-12; it is [ADR 0001](0001-domain-model.md), status Accepted.
