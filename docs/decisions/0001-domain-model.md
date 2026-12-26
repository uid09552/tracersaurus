# ADR 0001: Domain model

* Status: Accepted
* Date: 2026-12-12
* Approver: max rgbg

## Context

The draft contract in [api/openapi.yaml](../../api/openapi.yaml) rests on the assumptions listed in its `info.description`. The [concepts brief](../../concepts_brief.md) lists four blockers (1, 2, 5 and 8). Until they are settled, each key question below has more than one valid answer:

1. What was in release 3.4, and when was it released?
2. Which sub-component versions were in release 3.4?
3. Which releases contain sub-component version 1.2, and when was each released?

This record settles the release unit, the meaning of "released", how history is corrected, how packages are identified, and the default for stage rules. It also answers the brief's open questions 1 (release unit), 2 (which date), 5 (SBOM re-upload) and 6 (phase boundary). The brief's blockers and open questions are separate lists. Version equality and ordering (`1.2` against `1.2.0`, pre-releases, a `v` prefix) and purl normalization are left to the glossary in task T0.3, and nothing here depends on them beyond "compared as T0.3 defines".

Task IDs refer to [tasks.md](../../tasks.md). Operation names such as `listPackageDependents` are `operationId`s in the contract.

### Terms

The glossary (T0.3) defines these fully and must not add synonyms.

* **Tenant:** an isolated organization. Every row belongs to exactly one tenant.
* **Project:** a group of services in a tenant, with its own ordered stages.
* **Service:** a first-party deployable unit in a project.
* **Service version:** one built version of a service, such as `orders 3.4.0`. **It is the release unit.** "Release" in the README and the brief means a service version, so "release 3.4" means "version 3.4 of a named service". Two services in one project can both have a 3.4; they are two releases.
* **Stage:** a named step in a project's release path, such as `int`, `alpha` or `prod`. It has a stable ID and a position. A rename changes only its name.
* **Stage event:** an append-only fact about one service version at one stage, of kind `planned` (with a planned date), `released` (with an actual time) or `skipped` (with a reason). An event is **live** until a later event supersedes it.
* **Release-of-record stage:** the one stage per project that carries the `releaseOfRecord` flag.
* **Release time:** the actual time of the live `released` event of a service version at its project's release-of-record stage. It is derived, never stored. A service version without one has no release time yet.
* **Stage rule:** whether a stage is `mandatory` or `optional` for a service.
* **Package:** one version of a third-party component, per tenant, identified by a package key (decision E). It comes from an SBOM or is linked by hand.
* **Dependency:** a directed link from a service version to a package or to another service version, recorded by hand (`manual`) or extracted from an SBOM (`sbom`).
* **Package edge:** a link from one package to another, as stated by one SBOM revision. It belongs to that revision.
* **SBOM** (software bill of materials) **revision:** one uploaded CycloneDX or SPDX file for a service version. The file is stored unchanged, once per tenant, keyed by its SHA-256.
* **Current revision:** the newest revision of a service version whose parsing succeeded.
* **purl:** a package URL, such as `pkg:npm/lodash@4.17.21`.

"Component" means an entry inside an SBOM document and nothing else.

### The contract's assumptions

| Assumption in `info.description` | Result |
| --- | --- |
| The unit of release is a service version; no project-wide release | Confirmed (A1) |
| A stage event is append-only; current state is derived | Confirmed, with the derivation rule in C1 |
| A package is identified by a normalized purl, per tenant | Confirmed, with a fallback key for packages without a purl (E1, follow-up 9) |
| A dependency points from a service version to a package or another service version | Confirmed. Package edges are separate and belong to an SBOM revision (C/D) |
| The tenant is never a parameter | Confirmed (invariant 1) |
| API keys belong to a person, managed under `/me/api-keys` | Not part of the domain model; owned by the auth design (task T0.7a) and the API key ADR (task T0.7, item f). Unchanged |

## Options

**A. Release unit**
* **A1. The service version.** Pro: matches the contract, the tasks and how pipelines publish. Con: a product-level "release 3.4" has no direct answer in v1.
* **A2. A project release that groups service versions.** Pro: answers the product question. Con: a new entity, membership rules (can a version be in two releases, can membership change after release), and a choice whether stage events attach to the release or its members.

**B. Which time answers "when was it released"**
* **B1. The release-of-record stage's actual time.** Pro: one answer per project, stable when stages are added. Con: moving the flag changes past answers.
* **B2. The furthest stage reached.** Pro: no flag to manage. Con: the answer changes when stages are added, removed or reordered.

**C. Correcting stage history**
* **C1. Append-only events with superseding corrections.** Pro: history is evidence; no update path can forget the audit. Con: the current state needs a derivation rule.
* **C2. Editable rows plus an audit log.** Pro: simple reads. Con: the log is the only evidence, and every write path must remember to write it.

**D. SBOM re-upload**
* **D1. A different file adds a revision.** Pro: earlier contents stay readable. Con: storage grows.
* **D2. A different file replaces the old one.** Pro: simple. Con: "what was in 3.4" changes without a trace.

**E. Package identity**
* **E1. Normalized purl per tenant, plus a prefixed fallback key.** Pro: a standard identifier; no data shared between tenants. Con: a package without a purl and the same package with a purl stay two rows.
* **E2. Package rows shared by all tenants.** Pro: less storage. Con: a shared row is a channel between tenants and breaks row-level security on every table.
* **E3. One table for services and packages.** Pro: one node type in the graph. Con: services have stages, rules, versions, notes and an owning project; packages have none of these. Every query would need a type filter, and a missed filter mixes first-party and third-party data in the key questions.

**F. A stage with no stored rule**
* **F1. Mandatory.** Pro: fails closed; a forgotten rule is noticed. Con: every optional stage must be configured per service.
* **F2. Optional.** Pro: little setup; teams mark only what they enforce. Con: a forgotten rule looks like a deliberate skip.

**G. Removing a manual dependency**
* **G1. Append-only links** (an unlink is recorded). Pro: contents history is complete. Con: one more event type and projection.
* **G2. Hard delete.** Pro: simple. Con: past contents of a version can change without a trace in the data.

## Recommendation

* **A1.** There is no project-wide release in v1. A later version can add one (A2), for example as an aggregate service whose service-version dependencies are its members, or by grouping on a version tag. Neither changes anything decided here.
* **B1, with retroactive moves.** Each project has exactly one release-of-record stage among its non-archived stages. A new project flags its last default stage. A `user` may move the flag. The move updates the stage's audit fields, is logged, and changes the release time of every service version in the project; past answers are not kept (the approver's choice; "as of" queries remain under "Later" in tasks.md). Archiving the release-of-record stage is rejected (409) until the flag is moved.
* **C1, with this derivation.** For each service version and stage, among live events:
  1. A live `released` event gives state `released` and its actual time.
  2. Otherwise a live `skipped` event gives state `skipped`.
  3. Otherwise the newest live `planned` event (by `recordedAt`) gives state `planned` and its date.
  4. Otherwise the state is `notPlanned`.

  Rules:
  * Only a live event of the same service version and stage can be superseded; anything else is rejected (422). An event can be superseded once; a second attempt is rejected (409). Any kind may supersede any kind, so a wrong release is retracted by a superseding `planned` or `skipped` event.
  * At most one live `released` event per service version and stage: a second one is rejected (409) unless it supersedes the first. A `skipped` event while a live `released` exists is rejected (409) unless it supersedes it.
  * A new `planned` event does not need to supersede an earlier one; the newest wins and the earlier stays in history.
  * A `skipped` event on a stage that is mandatory for the service is rejected (422). Each `skipped` event stores the rule in force when it was recorded, so a later rule change does not make past skips look invalid.
  * Stage order is not enforced: `prod` may be released before `int`.
  * The database enforces the single-supersede and single-live-release rules with unique constraints, so two concurrent writers cannot both succeed. A concurrency test covers it.
* **D1, with this meaning of "current".** Uploading the bytes of the current revision again changes nothing and returns it (200). Uploading the bytes of an earlier revision adds a new revision that points to the stored file, and it becomes current at once because it is already parsed. Any other file adds a revision that is `pending` until parsed. A revision becomes current only when parsing succeeds; a failed parse writes no dependencies and leaves the previous revision current. Files are deduplicated per tenant by SHA-256 and never matched across tenants. Dependencies and package edges extracted from a revision are derived data that can be rebuilt from the stored bytes. Only the current revision's dependencies count as the service version's `sbom` dependencies.
* **E1, with this key.**
  * A package with a purl is keyed by its normalized purl, version string included (normalization per T0.3).
  * A package without a purl is keyed `nopurl:<type>/<name>@<version>`. `<type>` is the SBOM component type or `unknown`, and `<version>` is `unknown` when missing. Values are trimmed, limited to 512 characters and to printable characters, and marked as having no purl. Purl keys start with `pkg:`, so the two kinds cannot collide.
  * A later SBOM that gives the same package a purl creates a separate row. Question 3 then needs both, and the package search finds both by name.
  * Manual links to a package need a purl.
  * Package rows and package edges are never shared between tenants. Matching an SBOM package to a first-party service uses the service's optional purl (cross-product resolution, T6.4).
* **E3 is not taken** (see Options).
* **F2** (the approver's choice). A service with no rule for a stage may skip it; `mandatory` must be set explicitly. This applies to the release-of-record stage too: if it is skipped, the service version has no release time but still appears in dependency lookups.
* **G2** (the approver's choice). Manual dependencies may be deleted. This is the one stated exception to append-only history: a version's manual contents show the current links, and a deletion is visible only in logs.
* **Contents of a service version.** Its direct dependencies are its manual dependencies plus the current revision's `sbom` dependencies, each tagged with its source. If both name the same target, it appears twice, once per source. The two are not reconciled. "Contains" means a direct dependency on an exact version string; a version range in an SBOM is stored as given and not interpreted. Transitive contents come from `getDependencyGraph`, which stops at its node and depth caps and sets `truncated`.
* **Answers to the three key questions:**
  1. `getServiceVersion` for stages and the release time (follow-up 12), plus `listDependencies`.
  2. `listDependencies` for direct contents, `getDependencyGraph` for transitive contents.
  3. `listPackageDependents` with `transitive=false` (follow-up 13 makes it the default), with each dependent's release time. For a first-party sub-component, the service-version dependents operation (T0.6a item 2).
* **Phase boundary.** tasks.md already orders manual dependencies (phase 6) before SBOM ingestion (phase 7), so questions 2 and 3 work from manual data first.
* **Rollback and redeploy.** A version is released to a stage once. Redeploying an older version is not recorded in v1. If it is added later, it is a separate event kind that never counts toward the release time.

### Invariants

Changing any of these needs a new ADR that a person approves:

1. **Tenant isolation.** Every row belongs to one tenant, enforced by Postgres row-level security. The tenant comes only from the validated token or the API key's owner. References between rows carry the tenant in the foreign key, so no row can point into another tenant. Dev mode runs in the tenant `demo` under the same rules.
2. **Immutability.** Stage events are append-only and corrected only by superseding events. Stored SBOM files and revisions are never changed or overwritten. Manual dependencies are the stated exception (G2).
3. **Release unit and identity.** The service version is the release unit. Packages are keyed per tenant by normalized purl or by the `nopurl:` key. `bom-ref` and `SPDXID` are never keys outside their document.
4. **Release time.** It is the actual time of the release-of-record stage.

Roles are owned by the authentication ADR (task T0.7, item b), not by this record.

## Decision

Accepted on 2026-12-12 by max rgbg: the recommendation above, including the invariants. The contract changes listed under Migration and rollout (T0.6a items 9 to 16) are not approved by this record; each needs approval under G1.

Review: eight fresh-context Goldfish reviewers read the first draft; their findings and how each was resolved were weighed before approval. The second draft was not reviewed again.

## Consequences

**Security** ([security.md](../guardrails/security.md))

| Item | Answer |
| --- | --- |
| A01 Access control, tenant isolation | Row-level security on every table, tenant-carrying foreign keys, and `supersedes` limited to the same service version and stage. Tests (T1.4, T1.8): the same purl in two tenants gives two packages; `listPackageDependents` and `getDependencyGraph` never return another tenant's rows; a `supersedes` or dependency target from another tenant gets 404, like a missing ID; the same SBOM file in two tenants gives two revisions and neither response reveals the other; moving the flag in one tenant changes nothing in another |
| A05 Injection | Fallback keys come from untrusted SBOM text: prefixed, length and character limited, stored as data only |
| A06 Resource limits | History only grows: per-tenant limits for SBOM bytes and counts (T1.15) |
| A08 Integrity | Append-only stage events, SBOM files keyed by SHA-256, revisions never overwritten. Manual dependencies are the exception (G2) |
| A09 Logging | Stage events, corrections, flag moves and manual dependency deletions are logged with actor, tenant and source |
| A10 Fail closed | A failed parse writes nothing and never becomes current |
| MCP and untrusted text | `reason` is capped (1,000 characters) and is untrusted content when returned to AI clients (T8b.6) |
| Vulnerability data | Vulnerability and VEX sections are stored inside the raw file but never parsed, indexed or returned except as the original file |
| Tenant deletion | Append-only applies for the life of a tenant. Deleting or exporting a tenant is decided in T0.10 |

**Operations.** Stage events are small. SBOM revisions can be large, so the limits of T1.15 apply. Retention and export per tenant are under "Later" in tasks.md and need a decision before the first release.

**Behavior.** With F2, a stage nobody configured can be skipped without an error. The staging board shows each stage's requirement, so a missing `mandatory` rule is visible. With G2 and retroactive flag moves, some past answers can change; this record states it instead of hiding it.

**Requirements (G10).** This is a decision record and is exempt from test-first. T0.4 turns these rules into requirements with Given/When/Then scenarios: the derivation rule and each rejection in C1, the release-time rule, the D1 upload outcomes, the fallback key, flag moves and archiving, and F2. T0.5 encodes the three key questions in the golden dataset, including a skipped release-of-record stage, a failed parse, and a re-upload of an earlier revision.

**Migration and rollout.** Nothing is built, so there is no data migration. Documents updated with this record: the index in [docs/decisions/README.md](README.md), section 7 of [ARCHITECTURE.md](../../ARCHITECTURE.md), and in tasks.md the T0.2 row and the T3.3 done-when (both said "mandatory"). Contract changes for T0.6a, each needing approval under G1 (numbered after the existing eight items):

9. **Package key.** Make `purl` optional on `Package`, `PackageRef` and graph nodes, and add a required `key` and a `purlMissing` flag. This breaks the response shape, which is acceptable only because the contract is still `0.1.0-draft`.
10. **Stage rule default.** `getStageRules`: "Stages without a stored rule are optional".
11. **Release-of-record moves.** Describe the retroactive effect on `releaseOfRecord`, add `audit` to `Stage`, and return 409 when archiving the release-of-record stage.
12. **Release time.** Add a derived `releasedAt` to `ServiceVersion` and `Dependent`, omitted when there is none.
13. **Direct by default.** Change the `transitive` default of `listPackageDependents` to `false`.
14. **Rule in force.** Add `requirementAtEvent` to `skipped` stage events.
15. **Re-upload of an earlier revision.** `uploadSbom` adds a new current revision instead of returning the existing one.
16. **Supersede rules.** Document the 409 and 422 cases from C1 on `recordStageEvent`.

## Amendment: rollback (2026-12-26)

Approved by the user, 2026-12-26 ([design](../designs/roll-back-release.md)). A new event kind `rolledBack` takes a version back from a stage. It replaces two rules above:

* "At most one live `released` event per service version and stage" becomes: the live `released` and `rolledBack` events of a version at a stage alternate by actual time, then `recordedAt`, starting with `released`. A version is published from a release until the next rollback, and can be released again after it. The only two releases that may follow each other are a release and the one that supersedes its rollback with the same actual time; they count as one.
* "A version is released to a stage once" (Rollback and redeploy) no longer holds. A rollback never counts toward the release time, which is the actual time of the newest live `released` event.

The database cannot express the alternation as a unique constraint: writers for one version are serialized by the lock on its row, and a concurrency test covers it.
