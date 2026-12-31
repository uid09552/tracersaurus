# Glossary and data model

* Status: Accepted
* Approver: max rgbg, 2026-12-12
* Task: T0.3 ([#6](https://github.com/uid09552/tracersaurus/issues/6))
* Built on: [ADR 0001](../decisions/0001-domain-model.md) (domain model)
* Review: [00-glossary.md.review.md](00-glossary.md.review.md)

> This document defines behavior: version identity and ordering, the latest version, purl normalization and package identity, and the meaning of "contains". Later tasks use its case tables as test oracles (T4.1, T6.1). It changes only with a person's approval (G2).

Every term used in [api/openapi.yaml](../../api/openapi.yaml) and the README feature list is defined here. Other documents use these words with these meanings and add no synonyms. Where the contract or the README does not yet match, the follow-up is listed under [Contract gaps](#contract-gaps).

## 1. Terms

### Tenancy and access

* **Tenant.** An isolated organization. Every stored row other than the tenant row itself belongs to exactly one tenant, and no data is shared between tenants. The tenant of a request comes only from the validated token or from the owner of the API key, never from a parameter.
* **User.** A person known to Tracersaurus through the identity provider, identified by the token's subject (`subject`) with a `displayName`. A user record is created at first login. (`user` is also a role name; see Role.)
* **Role.** What a caller may do in its tenant: `viewer` reads, `user` reads and writes. It comes from a claim in the token, or from an API key. A key's effective role is the lower of its own role and its owner's current role. A missing or unknown role means no access. Roles apply to the whole tenant; there is no per-project access control. `x-roles` in the contract lists the roles each operation allows.
* **API key.** A secret owned by one user, used by pipelines and MCP clients and sent in the `X-API-Key` header as `trsk_<id>_<secret>`. It has a `name`, a role (`user` or `viewer`), a `prefix` (its first characters, to recognize it), a required `expiresAt` at most 365 days ahead, and `lastUsedAt`. `revokedAt` is set when it is revoked; a revoked or expired key stops working at once. The full key (`secret`) is returned only in the create response and stored only as a hash. Keys are managed under `/me/api-keys`, only from a logged-in session (the README's **settings page**).
* **Authentication method** (`authMethod`). How the current request was authenticated: `jwt`, `apiKey` or `dev`.
* **Dev mode.** `tracersaurus serve --dev-mode`: authentication is off and every request runs as role `user` in the tenant `demo`. Local use only, with the safeguards in [docs/designs/auth-rbac-mcp.md](../designs/auth-rbac-mcp.md). `devMode` in `/me` is true while it is on. The tenant name `demo` is reserved for it.
* **Actor.** Who did something: `kind` (`user` or `apiKey`), `id` and `displayName`. For an API key, the key's owner is the person responsible.
* **Audit.** The `createdAt`, `createdBy` and `updatedAt` fields of an entity. API keys carry `createdAt` and `createdBy` directly.

### Projects and stages

* **Product.** README wording for what a tenant builds and ships. Not an entity: in this model a product is one or more projects and their services.
* **Project.** A group of services in a tenant, with its own ordered stages. It has a name and labels and can be archived.
* **Label.** A word on a project, such as `payments`, used to find projects: lowercase letters, digits and `. _ -`, starting with a letter or digit, up to 63 characters. Up to 20 per project. Not key-value (compare Tag).
* **Tag.** A key-value pair on a service, a service version or a package, such as `license-file=https://…`. Keys are lowercase; values are free text up to 256 characters; up to 50 per item.
* **Stage.** A named step in a project's release path, such as `int`, `alpha` or `prod`. It has a stable ID and a position. A rename changes only its name. A project has at most 20 stages. A new project gets the stages given at creation, or `dev`, `qa`, `prod` if none are given.
* **Stage order.** The positions of a project's active stages, set as a whole by `reorderStages`. It is used for display and sorting only; it is not enforced on stage events.
* **Release-of-record stage.** The one active stage per project that carries `releaseOfRecord: true`. A new project flags its last stage. Moving the flag changes the release time of every service version in the project (ADR 0001, B1). It cannot be archived while it carries the flag. On a schedule entry, `releaseOfRecord` says whether the entry's stage carries the flag.
* **Archived.** Hidden from active use and kept for history. Archived projects, services and stages are excluded from lists and boards by default and keep all their data.
* **Stage rule.** Whether a stage is `mandatory` or `optional` for a service. A stage with no stored rule is `optional` (ADR 0001, F2).

### Services and releases

* **Service.** A first-party deployable unit in a project. It has a name, an optional description, tags, and an optional **service purl** (a purl without a version) that lets SBOM entries of other services resolve to it.
* **Service version.** One built version of a service, identified by its exact version string (section 3). **It is the release unit.** "Release" in the README and the brief means a service version: "release 3.4" is "version 3.4 of a named service".
* **Version string.** The text that names a service version, 1 to 128 characters, starting with an ASCII letter or digit and made of ASCII letters, digits and `. _ + ~ -`. Compared and ordered as in section 3.
* **Latest version** (`latestVersion`). Section 3, REQ-VER-003.
* **Release notes.** Markdown text on a service version, rendered sanitized and read-only.
* **Work item.** A feature or bug in an external tracker (TFS, Jira). Tracersaurus links to work items; it never creates or edits them.
* **Stage event.** An append-only fact about one service version at one stage, recorded through `recordStageEvent`:
  * **`planned`**, with a **planned date** (`plannedDate`, a plain date without time zone);
  * **`released`**, with an **actual time** (`actualAt`, an RFC 3339 UTC timestamp, defaulting to the server time);
  * **`skipped`**, with a `reason`; allowed only on an optional stage;
  * **`rolledBack`**, with a `reason` and an actual time (`actualAt`, defaulting to the server time and not later than it).

  Each event records `recordedAt`, `recordedBy` (an actor) and its **source**: `ci` (an API key) or `manual` (a logged-in person).
* **Supersede.** To correct an earlier event by recording a new one that names it in `supersedes` and gives a `reason`. The superseded event stays in history with `supersededBy`. An event is **live** until it is superseded. "Live" applies only to stage events. The rules are in ADR 0001, C1.
* **Stage state.** The derived state of a service version at a stage: `released`, `skipped`, `planned` or `notPlanned`, from its live events in that order of precedence. Among live `planned` events, the newest by `recordedAt` gives the planned date (ADR 0001, C1).
* **Stage status.** The stage state together with the stage's requirement, planned date and actual time, as returned per stage on a service version. While a released version is rolled back from the stage, the status also has `rolledBackAt`; the state stays `released`.
* **Roll back.** To take a published service version back from a stage with a `rolledBack` event. Nothing is deleted, and the version can be released there again. The live `released` and `rolledBack` events of a version at a stage alternate by actual time, then `recordedAt`, starting with `released` (REQ-EVT-012).
* **Published.** A service version is published to a stage from the time of a `released` event until the time of the next `rolledBack` event.
* **Release time.** The actual time of the newest live `released` event of a service version at its project's release-of-record stage. Derived, never stored. A service version without one has no release time yet. This is the answer to "when was it released". A rollback does not change it.
* **Staging board.** For one project, per service and per stage (the README's **staging view**): `latestReleased` is the service version published to that stage whose newest live `released` event there has the newest actual time, ties broken by the higher version in total order (section 3); `nextPlanned` is the service version in state `planned` there with the earliest planned date, ties broken by the lower version in total order.
* **Schedule.** The planned and actual stage dates in a date range, both ends inclusive, one **schedule entry** per (service version, stage) with a planned date or an actual time in the range. Each entry carries the service version, its `projectName`, the stage and `releaseOfRecord`. The README's **release calendar** (weekly and monthly views) and **table view** read it.
* **Late** (REQ-SCH-001). A schedule entry is late when it has a planned date and either the state is `planned` and the planned date is before today (UTC), or the stage was released on a later UTC date than the planned date. This follows `ScheduleEntry.late` in the contract.
* **Release status** (REQ-REL-002). `overdue`, `released` or `open`, first match. `overdue`: a stage in state `planned` has a planned date before today (UTC). `released`: published at the release-of-record stage, every mandatory stage is **done** (published or skipped), and no stage is `planned`. `open`: everything else. Approved by the user, 2026-12-28.
* **Upstream / downstream release** (REQ-REL-003, REQ-REL-004). Upstream of a release are the service versions it depends on directly, linked by hand or resolved from its current SBOM; downstream are the service versions that depend on it directly. Packages are not releases. Approved by the user, 2026-12-28.
* **Idempotency key.** The required `Idempotency-Key` header on `recordStageEvent`, 8 to 128 characters. The same key with the same body returns the original event; the same key with a different body is a conflict (409). Its scope and retention are contract gap 24. `putServiceVersion` and `addDependency` need no key: they are idempotent by their natural key.

### Dependencies and SBOMs

* **Package.** One version of a third-party component, per tenant, identified by its **package key** (section 4, REQ-PURL-002). It comes from an SBOM or is linked by hand. Its `type`, `namespace` and `name` are the purl's parts; `licenses` are the SPDX license expressions the SBOMs declare, shown and not evaluated; `dependentCount` is the number of service versions that contain it directly.
* **purl** (package URL). A standard identifier for a package, such as `pkg:npm/lodash@4.17.21`, normalized as in section 4.
* **Component.** An entry inside an SBOM document. Used for SBOM content only, never for services.
* **Dependency.** A directed link from a service version (the **source**) to a **target**: a package or another service version. Its **origin** (`source` in the contract, see contract gap 17) is `manual` (linked by hand) or `sbom` (extracted from an SBOM revision). Manual dependencies may be deleted (ADR 0001, G2); SBOM dependencies change only with a new revision. `hasChildren` says whether the target has further links (section 5).
* **Package edge.** A link from one package to another, as stated by one SBOM revision. It belongs to that revision and is rebuilt with it.
* **Direct dependency.** A dependency of the service version itself.
* **Transitive dependency.** Section 5.
* **Contains.** Section 5.
* **Dependent.** A service version that contains a given package or service version. **Direct** if it depends on it itself, **transitive** otherwise, with one `path` of node labels from the dependent to the target: a shortest path, ties broken by node labels in byte order.
* **Dependency graph.** The nodes (service versions and packages) and edges reachable from one service version (`rootId`), cut at `depth` and at `maxNodes`; `truncated` is true when a cap cut it. A node's `label` is the service or package name. A node is **unresolved** when it is a package whose purl looks like a first-party service but matches no registered service purl. The README's **drill-down** and **tree view** expand it one level at a time; **graph search** is the dependents and package search operations.
* **Cross-product resolution.** Matching a package from an SBOM to a first-party service version, when the package's purl without its version equals a service purl and its version is exactly a version string of that service. The match links service versions across projects (T6.4).
* **Dependency inventory** (the contract's "asset database"). The tenant's packages, searchable with `searchPackages`.
* **SBOM** (software bill of materials). A CycloneDX JSON (1.4 to 1.7) or SPDX JSON (2.2, 2.3) document that lists the components of a service version. Vulnerability and VEX sections are ignored.
* **SBOM file.** The uploaded bytes, stored unchanged, once per tenant, keyed by their SHA-256 (`sha256`), with their size (`sizeBytes`).
* **SBOM revision.** One upload for a service version, pointing to an SBOM file. The contract calls it `Sbom` (`listSboms`, `sbomId`, `currentSbomId`). It has a `format` (`cyclonedx`, `spdx`), a `specVersion`, a parse `status` (`pending`, `parsed`, `failed`), an `error` when parsing failed, `uploadedAt`, `uploadedBy` (an actor) and, when parsed, a component count.
* **Current revision.** The newest revision of a service version whose parsing succeeded (`current: true`). Only its dependencies count as the service version's `sbom` dependencies (ADR 0001, D1).

### API conventions

* **ID.** An opaque identifier (a UUID). Clients do not parse it.
* **Page and cursor.** List operations return `items` and, when more exist, a `nextCursor` to pass back as `cursor`.
* **Problem.** An RFC 9457 error body with `type`, `title`, `status` and a `traceId`. `errors` lists the invalid fields; `allowed` lists the valid values when a value was not allowed, such as stage names.
* **MCP** (Model Context Protocol). The interface AI assistants use; its tools call the same use cases and follow the same roles as REST.

## 2. Data model

Every entity other than TENANT has a `tenant_id`, enforced by row-level security. Every reference between entities carries the tenant in its foreign key, so no row can point into another tenant. Labels and tags are columns of their owner, not separate entities.

```mermaid
erDiagram
    TENANT ||--o{ USER : has
    TENANT ||--o{ PROJECT : has
    TENANT ||--o{ PACKAGE : has
    TENANT ||--o{ SBOM_FILE : stores
    USER ||--o{ API_KEY : owns
    PROJECT ||--|{ STAGE : "orders (1 to 20)"
    PROJECT ||--o{ SERVICE : contains
    SERVICE ||--o{ STAGE_RULE : sets
    STAGE ||--o{ STAGE_RULE : "is subject of"
    SERVICE ||--o{ SERVICE_VERSION : has
    SERVICE_VERSION ||--o{ STAGE_EVENT : records
    STAGE ||--o{ STAGE_EVENT : "is target of"
    STAGE_EVENT |o--o| STAGE_EVENT : supersedes
    SERVICE_VERSION ||--o{ DEPENDENCY : "is source of"
    DEPENDENCY }o--o| PACKAGE : "targets (package)"
    DEPENDENCY }o--o| SERVICE_VERSION : "targets (service version)"
    SERVICE_VERSION ||--o{ SBOM_REVISION : has
    SBOM_FILE ||--o{ SBOM_REVISION : "is content of"
    SBOM_REVISION ||--o{ DEPENDENCY : "yields (sbom)"
    SBOM_REVISION ||--o{ PACKAGE_EDGE : states
    PACKAGE ||--o{ PACKAGE_EDGE : "from / to"

    TENANT { uuid id  text name }
    USER { uuid tenant_id  text subject  text display_name }
    API_KEY { uuid tenant_id  uuid owner_id  text role  text hash  text prefix  timestamptz expires_at  timestamptz revoked_at }
    PROJECT { uuid tenant_id  text name  text_array labels  bool archived }
    STAGE { uuid tenant_id  uuid project_id  text name  int position  bool release_of_record  bool archived }
    SERVICE { uuid tenant_id  uuid project_id  text name  text purl  jsonb tags  bool archived }
    STAGE_RULE { uuid tenant_id  uuid service_id  uuid stage_id  text requirement }
    SERVICE_VERSION { uuid tenant_id  uuid service_id  text version  text release_notes  jsonb tags }
    STAGE_EVENT { uuid tenant_id  uuid service_version_id  uuid stage_id  text kind  date planned_date  timestamptz actual_at  text reason  uuid supersedes  text source  timestamptz recorded_at  text requirement_at_event }
    DEPENDENCY { uuid tenant_id  uuid service_version_id  text origin  uuid target_package_id  uuid target_service_version_id  uuid sbom_revision_id  text purl_as_given  jsonb qualifiers }
    PACKAGE { uuid tenant_id  text key  text purl  bool purl_missing  jsonb tags }
    PACKAGE_EDGE { uuid tenant_id  uuid sbom_revision_id  uuid from_package_id  uuid to_package_id }
    SBOM_FILE { uuid tenant_id  text sha256  bytea content }
    SBOM_REVISION { uuid tenant_id  uuid service_version_id  uuid sbom_file_id  text status  bool current }
```

Cardinalities in words:

* A service version is unique per (tenant, service, exact version string).
* A package is unique per (tenant, package key).
* An SBOM file is unique per (tenant, sha256).
* A stage rule is unique per (tenant, service, stage).
* A dependency has exactly one target: a package or a service version. It has an SBOM revision exactly when its origin is `sbom`, and that revision belongs to the dependency's own service version.
* An event supersedes at most one event and is superseded at most once, and only an event of the same service version and stage.
* The live `released` and `rolledBack` events of a service version at a stage alternate, starting with `released`: it is published to a stage at most once at a time.

The diagram names columns to show keys and references. The schema itself is designed and approved in the migration tasks (T1.3 onward). Those tasks must solve, at least:

* foreign keys that also tie a stage event or stage rule to a stage of the same project, and an SBOM dependency to a revision of the same service version;
* a way to enforce that releases and rollbacks alternate per stage, also for concurrent writers, since "live" is derived;
* a stored, locale-independent sort key for version order (section 3), so `sort=version` can use cursor pagination;
* an index on the package key that survives long keys (for example on a hash of the key).

## 3. Version identity, ordering and latest version

### Identity (REQ-VER-001)

Two version strings name the same service version only if they are **exactly equal**, character for character and case-sensitive. `1.2`, `1.2.0`, `v1.2` and `1.2.0+build.7` are four different service versions. No version string is trimmed, lowercased or rewritten. (Reporting look-alike versions to the client is contract gap 25.)

### Version order (REQ-VER-002)

All character tests are ASCII: "letter" means `A` to `Z` and `a` to `z`, "digit" means `0` to `9`, and "byte order" means comparing byte by byte, where a string that is a prefix of the other comes first.

To compare two version strings, parse each:

1. **Prefix.** If the string starts with `v` or `V` followed by a digit, drop that one letter.
2. **Build metadata.** Everything from the first `+` is build metadata. It is ignored for version order and never validated: `1.2.0+` and `1.2.0+a..b` are parseable.
3. **Pre-release.** In what remains, everything after the first `-` is the pre-release, split on `.` into identifiers. The part before it is the core.
4. **Core.** The core must be one or more parts made only of digits and separated by `.`, such as `1`, `1.2`, `1.2.3.4` or `2026.12.01`. Otherwise the whole string is **unparseable**. An empty part or an empty pre-release identifier (`1..2`, `1.2.0-`, `1.2.0-rc..1`) also makes it unparseable.

Then compare, in this order:

1. A parseable string comes before an unparseable one.
2. Two parseable strings: compare the core parts as whole numbers from left to right, treating missing parts as `0` (`1.2` equals `1.2.0`; `01` equals `1`). Numbers have no size limit: compare them without leading zeros, first by length, then in byte order.
3. Equal cores: a string without a pre-release comes after one with a pre-release (`1.2.0-rc.1` before `1.2.0`).
4. Two pre-releases: compare identifiers from left to right. An identifier of digits only compares as a number and comes before any other identifier. Two other identifiers compare in byte order, so case matters (`RC` before `rc`) and `rc` comes before `rc1`. If all compared identifiers are equal, the shorter list comes first.
5. Two unparseable strings: compare them as in step 6.

If version order finds two strings **equivalent**, the **total order** breaks the tie:

6. Compare the full original strings in byte order.

The total order gives every set of versions one reproducible order.

**Sorting.** Sorting by `version` lists the parseable versions in ascending total order, then the unparseable ones in ascending byte order. Sorting by `-version` lists the parseable versions in descending total order, then the unparseable ones in descending byte order. **Unparseable versions come last in both directions.**

### Latest version (REQ-VER-003)

The **latest version** (`latestVersion`) of a service is the first row of its versions sorted by `-version`: the highest parseable version in total order, pre-releases included; only if none is parseable, the unparseable version that is last in byte order. A service without versions has none.

| # | Versions | Latest | Why |
| --- | --- | --- | --- |
| 1 | `1.2`, `1.2.0`, `main` | `1.2.0` | Equivalent; total order breaks the tie |
| 2 | `1.9.0`, `2.0.0-rc.1` | `2.0.0-rc.1` | Pre-releases count |
| 3 | `1.0.0`, `nightly` | `1.0.0` | Unparseable never wins over parseable |
| 4 | `main-abc123`, `nightly` | `nightly` | None parseable: last in byte order |
| 5 | `1.10.0`, `1.9.0`, `v1.10.0` | `v1.10.0` | Equivalent to `1.10.0`; `v` after `1` |

Sort example for {`1.10.0`, `1.9.0`, `main`, `nightly`}: `version` gives `1.9.0`, `1.10.0`, `main`, `nightly`; `-version` gives `1.10.0`, `1.9.0`, `nightly`, `main`.

### Version cases (oracle for REQ-VER-001 and REQ-VER-002)

Columns: `a` and `b`; `version` compares them in version order (steps 1 to 5); `total` compares them in total order; `same` says whether they name the same service version. `<` means `a` comes first in ascending order.

| # | a | b | version | total | same | Why |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | `1.2.0` | `1.2.0` | = | = | yes | Identical |
| 2 | `1.2` | `1.2.0` | = | < | no | Missing part is 0; `1.2` is a prefix |
| 3 | `1.2.3` | `1.2.3.0` | = | < | no | Missing part is 0 |
| 4 | `v1.2.0` | `1.2.0` | = | > | no | `v` dropped for order; `v` (0x76) after `1` (0x31) |
| 5 | `V1.2.0` | `v1.2.0` | = | < | no | `V` (0x56) before `v` |
| 6 | `v1` | `1` | = | > | no | `v` followed by a digit is dropped |
| 7 | `v` | `1` | > | > | no | A lone `v` is unparseable |
| 8 | `1.9.0` | `1.10.0` | < | < | no | Parts compare as numbers |
| 9 | `1.2.3.4` | `1.2.3` | > | > | no | Four parts; missing part is 0 |
| 10 | `1.02` | `1.2` | = | < | no | `02` equals `2`; `0` before `2` |
| 11 | `999999999999999999999.0` | `2.0` | > | > | no | No size limit |
| 12 | `2026.2.15` | `2026.12.01` | < | < | no | Date-like versions compare by parts |
| 13 | `2026.12.01` | `2026.12.1` | = | < | no | `01` equals `1` |
| 14 | `20261201` | `2026.12.01` | > | > | no | One part, 20261201 > 2026 |
| 15 | `0.9` | `1.0.0-alpha` | < | < | no | Core decides first |
| 16 | `1.2.0-rc.1` | `1.2.0` | < | < | no | Pre-release before release |
| 17 | `1.2.0-alpha` | `1.2` | < | < | no | Cores equal; pre-release first |
| 18 | `1.2.0-alpha` | `1.2.0-alpha.1` | < | < | no | Shorter identifier list first |
| 19 | `1.2.0-alpha.1` | `1.2.0-alpha.beta` | < | < | no | Numeric identifier before alphanumeric |
| 20 | `1.2.0-alpha.beta` | `1.2.0-beta` | < | < | no | `alpha` before `beta` |
| 21 | `1.2.0-beta.2` | `1.2.0-beta.11` | < | < | no | Numeric identifiers compare as numbers |
| 22 | `1.2.0-beta.11` | `1.2.0-rc.1` | < | < | no | `beta` before `rc` |
| 23 | `1.2.0-RC.1` | `1.2.0-rc.1` | < | < | no | ASCII: `R` before `r` |
| 24 | `1.2.0-1` | `1.2.0` | < | < | no | `-1` starts a pre-release |
| 25 | `1.2.0+build.7` | `1.2.0` | = | > | no | Build metadata ignored; `1.2.0` is a prefix |
| 26 | `1.2.0+build.7` | `1.2.0+build.10` | = | > | no | Build metadata never compares as a number: `7` after `1` |
| 27 | `1.2.0-rc.1+b1` | `1.2.0-rc.1` | = | > | no | Build metadata ignored |
| 28 | `1.2.0` | `main-abc123` | < | < | no | Parseable before unparseable |
| 29 | `main-abc123` | `nightly` | < | < | no | Both unparseable: `m` before `n` |
| 30 | `1.2~rc1` | `1.2` | > | > | no | `~` makes the core unparseable |
| 31 | `1..2` | `1.2` | > | > | no | Empty part: unparseable |
| 32 | `1.2.0-` | `1.2.0` | > | > | no | Empty pre-release: unparseable |
| 33 | `Nightly` | `nightly` | < | < | no | Unparseable strings compare by ASCII |
| 34 | `1.2.0+build-7` | `1.2.0` | = | > | no | `+` comes first, so `-7` is build metadata |
| 35 | `1.2+b-1` | `1.2` | = | > | no | Same: the `-` is inside build metadata |
| 36 | `1.2.0+` | `1.2.0` | = | > | no | Empty build metadata is parseable |
| 37 | `v1.2.0-rc.1` | `1.2.0-rc.1` | = | > | no | `v` dropped before a pre-release too |
| 38 | `1.2.0-rc-1` | `1.2.0-rc.1` | > | > | no | One identifier `rc-1`; `rc` is its prefix |
| 39 | `1.2.0-rc.01` | `1.2.0-rc.1` | = | < | no | `01` equals `1`; `0` before `1` |
| 40 | `1.2.0-rc` | `1.2.0-rc1` | < | < | no | `rc` is a prefix of `rc1` |
| 41 | `1.2.0-1a` | `1.2.0-1` | > | > | no | `1a` is alphanumeric; numeric comes first |

## 4. Purl normalization and package identity

### Normalization (REQ-PURL-001)

A purl is normalized when it is stored: on a service purl, a manual dependency, and every SBOM component. The rules are those of the [purl specification](https://github.com/package-url/purl-spec) (ECMA-427: `docs/specification/standard/Clause-5-Package-URL-Specification.md`, `docs/specification/how-to-build.md`, and the type definitions in `docs/types/definitions/<type>-definition.md`), applied for every type the specification defines, with the three deviations marked **(deviation)** below. T6.1 picks a purl library; this document lists only the project's decisions and the cases that check them.

1. **Scheme and type.** `pkg:` and the type are lowercase. Extra slashes after `pkg:` (`pkg://`) are removed.
2. **Namespace and name.** Leading and trailing `/` are removed before any other check. The type definition's case and character rules apply, for example:
   * `github`, `deb`: namespace and name lowercase;
   * `oci`: name lowercase;
   * `pypi`: name lowercase, each run of `-`, `_` and `.` replaced by one `-`;
   * `npm`, `maven`, `nuget`, `cargo`: kept as given (case-sensitive);
   * **(deviation)** `golang`: only the first namespace segment (the host, such as `github.com`) is lowercased. The rest of the path keeps its case, because Go module paths are case-sensitive and the specification's full lowercasing would merge different modules.
3. **npm scope.** The `@` of a scope is written `%40` (rule 7).
4. **Version.** Opaque: never lowercased or otherwise changed, apart from rule 7. `1.2` and `1.2.0` are different package versions.
5. **Qualifiers.** Keys are lowercase. A qualifier with an empty value is removed. Qualifiers are sorted by key. Two keys that are equal once lowercased are rejected.
6. **Subpath.** Leading and trailing `/` are removed before any other check.
7. **Encoding.** Each segment, the version and each qualifier value is first percent-decoded, then checked, then encoded again: every byte outside ASCII letters, digits and `. - _ ~` becomes `%XX` with uppercase hex digits, except `:`, which is never encoded. A space becomes `%20`, `+` becomes `%2B`, `@` becomes `%40`, and `/` inside a qualifier value becomes `%2F`. So `%2f`, `%2F` and a literal `/` in a qualifier value give the same result, and `%40` stays `%40`.

Rejected, not repaired. A manual dependency or service purl gets 422; an SBOM component falls back (below):

* a missing or invalid type;
* a namespace where the type prohibits one (`pypi`, `nuget`, `cargo`, `oci`), or none where it requires one (`golang`, `github`, `maven`, `deb`);
* an empty segment, or a subpath segment `.` or `..` **(deviation:** the specification's builder discards them; this project rejects them as a likely path trick**)**;
* a malformed percent escape (`%` not followed by two hex digits), a decoded NUL or other control character, or bytes that are not valid UTF-8;
* two qualifier keys that are equal once lowercased;
* more than 1,000 characters after normalization;
* a service purl with a version, or a manual dependency purl without one.

API input passes the contract's `Purl` pattern (`^pkg:[a-z][a-z0-9.+-]*/`) first, so an upper-case type or `pkg://` in a request gets 422 from schema validation. Rule 1 therefore matters only for SBOM input.

### Package key (REQ-PURL-002)

* With a purl, the **package key** is the normalized purl **without its qualifiers**: type, namespace, name, version and subpath. Two purls that differ only in qualifiers are one package. The qualifiers and the purl as given are kept on the SBOM dependency (`qualifiers`, `purl_as_given`).
* Without a usable purl, the key is `nopurl:<type>/<name>@<version>` (ADR 0001, E1), where each of the three parts is encoded as in rule 7, so `/` and `@` inside a part cannot make two keys equal. **(New rule, extends E1:)** an SBOM component whose purl is rejected also gets this key and is marked as having no purl; the rest of the SBOM is still parsed.
* Keys are per tenant: the same purl in two tenants gives two packages.

### Cases (oracle for REQ-PURL-001 and REQ-PURL-002)

`Source`: `spec` names the case ID in the purl-spec test suite (`tests/types/<type>-test.json`); `rule` means the case applies the rule numbered above. `Key` is shown only when it differs from the normalized purl.

| # | Input | Normalized | Key | Rule | Source |
| --- | --- | --- | --- | --- | --- |
| 1 | `pkg:PYPI/Django_package@1.11.1.dev1` | `pkg:pypi/django-package@1.11.1.dev1` | | 1, 2 | spec pypi-001 |
| 2 | `pkg:pypi/My.PyPI_.--._Package@1.11.1.dev1` | `pkg:pypi/my-pypi-package@1.11.1.dev1` | | 2 | spec pypi-022 |
| 3 | `pkg:npm/@babel/core#/googleapis/api/annotations/` | `pkg:npm/%40babel/core#googleapis/api/annotations` | | 3, 6 | spec npm-014 |
| 4 | `pkg:npm/core@2.0.1#/googleapis/api/annotations/` | `pkg:npm/core@2.0.1#googleapis/api/annotations` | | 6 | spec npm-017 |
| 5 | `pkg:npm/mypackage@12.4.5?vcs_url=git://host.com/path/to/repo.git%404345abcd34343` | `pkg:npm/mypackage@12.4.5?vcs_url=git:%2F%2Fhost.com%2Fpath%2Fto%2Frepo.git%404345abcd34343` | `pkg:npm/mypackage@12.4.5` | 7 | spec npm-012 |
| 6 | `pkg://npm/lodash@4.17.21` | `pkg:npm/lodash@4.17.21` | | 1 | rule |
| 7 | `pkg:npm/Lodash@4.17.21` | `pkg:npm/Lodash@4.17.21` | | 2 | rule |
| 8 | `pkg:npm/lodash@4.17.21-RC` | `pkg:npm/lodash@4.17.21-RC` | | 4 | rule |
| 9 | `pkg:maven/org.Apache.Commons/Commons-Lang3@3.12.0` | `pkg:maven/org.Apache.Commons/Commons-Lang3@3.12.0` | | 2 | rule |
| 10 | `pkg:github/Package-URL/Purl-Spec@v1.0` | `pkg:github/package-url/purl-spec@v1.0` | | 2, 4 | rule |
| 11 | `pkg:golang/GitHub.com/Sirupsen/Logrus@v1.9.0` | `pkg:golang/github.com/Sirupsen/Logrus@v1.9.0` | | 2 (deviation) | rule |
| 12 | `pkg:nuget/Newtonsoft.Json@13.0.1` | `pkg:nuget/Newtonsoft.Json@13.0.1` | | 2 | rule |
| 13 | `pkg:deb/Debian/CURL@7.50.3-1?distro=jessie&arch=i386` | `pkg:deb/debian/curl@7.50.3-1?arch=i386&distro=jessie` | `pkg:deb/debian/curl@7.50.3-1` | 2, 5 | rule |
| 14 | `pkg:npm/foo@1.0.0?Arch=x86&empty=` | `pkg:npm/foo@1.0.0?arch=x86` | `pkg:npm/foo@1.0.0` | 5 | rule |
| 15 | `pkg:generic/openssl@1.1.0g?download_url=https://openssl.org/source/openssl-1.1.0g.tar.gz` | `pkg:generic/openssl@1.1.0g?download_url=https:%2F%2Fopenssl.org%2Fsource%2Fopenssl-1.1.0g.tar.gz` | `pkg:generic/openssl@1.1.0g` | 7 | rule |
| 16 | `pkg:npm/lodash@4.17.21?package-id=abc` | `pkg:npm/lodash@4.17.21?package-id=abc` | `pkg:npm/lodash@4.17.21` | key | rule |
| 17 | `pkg:npm/%2540scope%2fx@1.0.0` | `pkg:npm/%2540scope%2Fx@1.0.0` | | 7: decode once, uppercase hex | rule |
| 18 | `pkg:generic/foo@1.0.0+build.7` | `pkg:generic/foo@1.0.0%2Bbuild.7` | | 7 | rule |
| 19 | `pkg:generic/my%20tool@1.0` | `pkg:generic/my%20tool@1.0` | | 7 | rule |
| 20 | `pkg:pypi/team/requests@2.31.0` | rejected | | namespace prohibited | rule |
| 21 | `pkg:nuget/acme/Newtonsoft.Json@13.0.1` | rejected | | namespace prohibited | rule |
| 22 | `pkg:golang/mux@v1.8.0` | rejected | | namespace required | rule |
| 23 | `pkg:maven/commons-lang3@3.12.0` | rejected | | namespace required | rule |
| 24 | `pkg:npm/foo@1.0#a/../b` | rejected | | `..` in subpath (deviation) | rule |
| 25 | `pkg:maven/org.apache//commons@1.0` | rejected | | empty segment | rule |
| 26 | `pkg:lodash` | rejected | | missing type | rule |
| 27 | `pkg:npm/foo%zz@1.0` | rejected | | malformed escape | rule |
| 28 | `pkg:npm/foo%00@1.0` | rejected | | control character | rule |
| 29 | `pkg:npm/foo@1.0?Arch=x86&arch=arm` | rejected | | duplicate qualifier key | rule |
| 30 | `pkg:generic/` followed by 1,000 `a` and `@1` | rejected | | over 1,000 characters | rule |

Fallback cases (SBOM components):

| # | Component | Key |
| --- | --- | --- |
| 31 | type `library`, name `left-pad`, version `1.3.0`, no purl | `nopurl:library/left-pad@1.3.0` |
| 32 | type `library`, name `a/b`, version `1@2`, no purl | `nopurl:library/a%2Fb@1%402` |
| 33 | type `library`, name `requests`, version `2.31.0`, purl `pkg:pypi/team/requests@2.31.0` | `nopurl:library/requests@2.31.0` (purl rejected) |

## 5. What "contains" means (REQ-DEP-001)

From ADR 0001:

* A service version **contains** a package or a service version **directly** if it has a dependency on it: an existing manual dependency, or an `sbom` dependency of its current revision. If both name the same target, they are two dependencies, one per origin; they are not reconciled.
* It contains it **transitively** if it can be reached through further links. From a package reached through SBOM revision R, follow only the package edges that R states; edges stated by other revisions or other services' SBOMs are never mixed in. From a target service version, follow its own direct dependencies and continue from there in the same way. A package reached through a manual dependency has no further links. A package linked to a service version by cross-product resolution continues into that service version.
* A link already on the current path is not followed again, so cycles end.
* "Contains version 1.2" means the exact version of the package key or the exact version string of the service version. Qualifiers do not take part (section 4). There is no version range matching. A version range written in an SBOM is stored as given and not interpreted.
* Without a qualifier, "contains" means **directly**.

## 6. The three key questions

The samples are illustrative, not a test oracle. IDs such as `sv-1` are placeholders for UUIDs. Fields marked "after T0.6a" are follow-ups from ADR 0001 and this document and do not exist yet.

**1. What was in `orders 3.4.0`, and when was it released?** Today the contract has no lookup by version string (contract gap 20), so the client lists the service's versions, then reads the dependencies.

```http
GET /api/v1/services/svc-orders/versions?sort=-version
```
```json
{ "items": [
  { "id": "sv-1", "serviceId": "svc-orders", "serviceName": "orders", "projectId": "p-1", "version": "3.4.0",
    "stages": [
      { "stageId": "st-int", "stageName": "int", "requirement": "optional", "state": "released", "actualAt": "2027-01-10T08:00:00Z" },
      { "stageId": "st-prod", "stageName": "prod", "requirement": "mandatory", "state": "released", "actualAt": "2027-01-16T09:30:00Z" } ],
    "releasedAt": "2027-01-16T09:30:00Z",
    "tags": {}, "audit": { "createdAt": "2027-01-09T12:00:00Z", "createdBy": { "kind": "apiKey", "id": "k-1", "displayName": "ci" } } } ] }
```
`releasedAt` is after T0.6a (item 12). Until then the client takes the `actualAt` of the stage flagged `releaseOfRecord` in `listStages`.

```http
GET /api/v1/service-versions/sv-1/dependencies
```
```json
{ "items": [
  { "id": "d-1", "serviceVersionId": "sv-1", "source": "sbom", "sbomId": "sb-2", "hasChildren": true,
    "target": { "kind": "package", "packageId": "pk-9", "purl": "pkg:npm/lodash@4.17.21", "name": "lodash", "version": "4.17.21" } },
  { "id": "d-2", "serviceVersionId": "sv-1", "source": "manual", "hasChildren": true,
    "target": { "kind": "serviceVersion", "serviceVersionId": "sv-7", "serviceId": "svc-auth", "serviceName": "auth", "projectId": "p-2", "version": "2.1.0" } } ] }
```
(`audit` omitted in the dependency samples.)

**2. Which sub-component versions were in `orders 3.4.0`?** Direct: `listDependencies` as above. Transitive: `getDependencyGraph`.

```http
GET /api/v1/service-versions/sv-1/dependency-graph?depth=10
```
```json
{ "rootId": "n1", "depth": 10, "truncated": false,
  "nodes": [ { "id": "n1", "kind": "serviceVersion", "label": "orders", "version": "3.4.0", "serviceVersionId": "sv-1" },
             { "id": "n2", "kind": "package", "label": "lodash", "version": "4.17.21", "purl": "pkg:npm/lodash@4.17.21", "packageId": "pk-9" } ],
  "edges": [ { "from": "n1", "to": "n2" } ] }
```

**3. Which service versions contain `lodash 4.17.21`, and when was each released?** `listPackageDependents` with `transitive=false` (the default after T0.6a, item 13). For a first-party sub-component, the service-version dependents operation (T0.6a item 2).

```http
GET /api/v1/packages/pk-9/dependents?transitive=false
```
```json
{ "items": [
  { "serviceVersion": { "kind": "serviceVersion", "serviceVersionId": "sv-1", "serviceId": "svc-orders", "serviceName": "orders", "projectId": "p-1", "version": "3.4.0" },
    "projectName": "shop", "direct": true, "releasedAt": "2027-01-16T09:30:00Z",
    "stages": [ { "stageId": "st-prod", "stageName": "prod", "requirement": "mandatory", "state": "released", "actualAt": "2027-01-16T09:30:00Z" } ] } ] }
```
`releasedAt` is after T0.6a (item 12).

## 7. Security and tenancy

Checked against [security.md](../guardrails/security.md) for what this document defines:

* **Tenant isolation (A01, REQ-TEN-001).** Packages, SBOM files and package edges are per tenant. The same purl, or the same SBOM bytes, uploaded in two tenants gives two rows each, and nothing in one tenant is visible from the other. Test: the golden dataset (T0.5) holds two tenants with an identical SBOM, and every key question asked in one tenant returns only that tenant's rows.
* **Bounded parsing (A05).** Version strings are at most 128 characters and purls at most 1,000 after normalization; parsing either is linear in its length, and version numbers are never converted to fixed-size integers. Malformed escapes, control characters and invalid UTF-8 are rejected (section 4).
* **Bounded graph work (A06).** Transitive queries are cut by `depth` and `maxNodes` and stop at cycles (section 5).
* **Untrusted text.** Package names, versions, tags, release notes and fallback keys come from users and SBOMs. REST and MCP return them as data; MCP tool output never presents them as instructions, and the UI renders release notes sanitized.

## Contract gaps

Found while writing this glossary. Each is a proposal for T0.6a and needs approval under G1. Items 9 to 16 are already listed in ADR 0001.

* **17. "source" means two things.** `Dependency.source` is `manual | sbom` and `StageEvent.source` is `ci | manual`. This glossary calls the first the dependency's **origin**. Proposal: rename `Dependency.source` to `origin`, or keep both and accept the overlap.
* **18. Tags on dependencies.** The README says tags attach to "services, versions and dependencies"; the contract has tags on services, service versions and packages, not on dependencies. Proposal: change the README to "packages", or add tags to dependencies.
* **19. Version order in the contract.** `listServiceVersions` says `version` "uses the documented version ordering"; link section 3.
* **20. No lookup by version string.** `GET /services/{serviceId}/versions/{version}` has only `put`, and `listServiceVersions` has no `version` filter. Proposal: add a `get` on that path.
* **21. README "A release is made of service versions".** It contradicts the release unit (ADR 0001, A1). Proposal: "A release is a service version."
* **22. `searchPackages` `sort=version`.** Package versions are opaque, so the order is undefined. Proposal: sort by the package key in byte order, or drop `version` from the sort options.
* **23. Qualifiers.** `Package.purl` is the key purl, without qualifiers (section 4). Proposal: add read-only `qualifiers` and `purlAsGiven` to SBOM dependencies, and normalize the `purl` parameter of `searchPackages` before matching.
* **24. Idempotency-Key scope.** The contract does not say whether a key is scoped per tenant, per caller or globally, or how long it is kept. Proposal: per tenant and per actor, kept at least 24 hours.
* **25. Look-alike versions.** Creating `v3.4.0` when `3.4.0` exists makes a second service version (REQ-VER-001). Proposal: `putServiceVersion` returns the order-equivalent existing versions in its response, so CI and the UI can warn.

## Requirements and tests (G10)

This document records decisions and is exempt from test-first, like ADR 0001. Its tables are the oracle for later tests, which read them from `docs/requirements/00-glossary.md`. A table is parsed by its header row; backticks around a cell are stripped.

* REQ-VER-001 and REQ-VER-002: a unit test in the domain crate reads the version cases table in section 3 and checks `version`, `total` and `same` for each row, both ways round (T4.1).
* REQ-VER-003: a unit test reads the latest-version table and the sort example (T4.1).
* REQ-PURL-001 and REQ-PURL-002: a unit test runs both tables in section 4 through the chosen purl library plus the project's own rules (T6.1). A row the library gets wrong is fixed in the project's rules, never by editing the row.
* REQ-SCH-001 (late), REQ-DEP-001 (contains) and REQ-TEN-001 (tenant isolation): Given/When/Then scenarios in T0.4 and the golden dataset in T0.5.

T0.4 adds the Given/When/Then scenarios for these IDs, including the staging board's `latestReleased` and `nextPlanned` rules.
