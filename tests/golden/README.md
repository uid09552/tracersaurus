# Golden dataset

* Status: Proposed
* Approver: — (record name and date here on approval)
* Task: T0.5 ([#8](https://github.com/uid09552/tracersaurus/issues/8))
* Built on: [glossary](../../docs/requirements/00-glossary.md), [ADR 0001](../../docs/decisions/0001-domain-model.md), [requirements](../../docs/requirements/README.md)

An oracle written from the glossary and ADR 0001, not from any implementation, so a mistake shared by code and its own tests still shows up (concepts brief, blocker 7). It changes only with a person's approval (guardrail G2). If the code disagrees with an expected answer, the code is wrong unless a person decides the answer is; a wrong answer is fixed here in its own approved change, never to make a test pass.

## Layout

```text
v1/
  dataset.json      tenants, callers and the ordered steps that build the data
  sboms/            SBOM fixtures uploaded by the steps (bytes are part of the oracle)
  expected/         expected answers, one file per query family
    staging-board.json  schedule.json  dependents.json  dependency-graph.json
    service-versions.json  sboms.json  search.json  isolation.json
```

## The data

Two tenants with overlapping names, so isolation is visible:

| Tenant | Project (labels; stages, release-of-record last) | Services (purl; versions) |
| --- | --- | --- |
| acme | `shop` (payments, web; int, prod) | `orders` (`pkg:generic/acme/orders`; 3.3.0, 3.4.0, 3.5.0-rc.1; prod mandatory), `cart` (`pkg:generic/acme/cart`; 1.9.0, 2.0.0, 2.1.0) |
| acme | `platform` (internal; dev, staging, live) | `auth` (`pkg:generic/acme/auth`; 2.0.0, 2.1.0) |
| globex | `shop` (web; int, prod) | `orders` (`pkg:generic/globex/orders`; 3.4.0) |

What it exercises:

* **Stage events:** planned, released and skipped events; a correction (`e7` supersedes `e6`); two plans for one stage where the newer wins (`e14`, `e15`); a skip of an optional stage that records `requirementAtEvent`; a skipped release-of-record stage (`cart 1.9.0`, no release time, still a dependent); late and on-time entries around `today` = 2027-01-20.
* **Dependencies:** manual links to packages and to service versions in another project; a **cycle** (`orders 3.4.0` → `auth 2.1.0` → `orders 3.4.0`); package edges scoped to their revision (`express` → `qs` only in orders' SBOM, `express` → `debug` only in auth's); a **cross-product link** (cart's SBOM lists `pkg:generic/acme/auth@2.0.0`, which resolves to the service version `auth 2.0.0`); a component without a purl (`nopurl:library/left-pad@1.3.0`); a qualifier that does not split a package (`?package-id=abc`).
* **SBOM revisions:** CycloneDX 1.4 and 1.6 and SPDX 2.3; a failed parse that leaves the previous revision current; a re-upload of an earlier revision's bytes that becomes current at once; a vulnerability section that must never surface; the same file uploaded in both tenants.

## Format

**Refs.** Everything is named by a symbolic ref, never by a UUID: tenants (`acme`), callers (`alice`), projects (`p.shop`, globex `g.p.shop`), stages (`p.shop/prod`), services (`s.orders`), service versions (`sv.orders.3.4.0`), stage events (`e7`), manual dependencies (`m1`), SBOM revisions (`sb.orders.r3`). Packages are named by their package key (`pkg:npm/lodash@4.17.21`, `nopurl:library/left-pad@1.3.0`) and resolved in the caller's tenant.

**Callers.** `alice` (`user`, JWT), `victor` (`viewer`, JWT), `ci` (an API key owned by alice, role `user`, so its events have source `ci`), `gina` (`user` in globex).

**Steps.** Run in list order. Each names the REST `operationId` (`op`), the caller (`as`), the server time to use (`at`, through the test clock), the refs it needs, and the request body with refs in place of IDs. `ref` names what the step creates. `uploadSbom` steps give the fixture file and content type; `thenParse: true` means run the worker until the queue is empty before the next step. Within one tenant, `at` never goes backwards.

**Expected answers.** Each file lists `cases`: a caller (`as`), parameters, a `compare` rule and the `expect`ed result. Unless `compare` says otherwise, an expected object is a subset match: listed fields must be equal, other response fields are ignored; "absent means absent" makes listed absences binding too. A case marked `pending` uses an operation the contract does not have yet (T0.6a); its loader skips it until the operation exists, and reports it as pending, not passed. Expected answers use the rules after ADR 0001's contract follow-ups (T0.6a items 9 to 16), for example `releasedAt`, direct-by-default dependents and the earlier-revision re-upload.

## How loaders use it

1. Start the application with a disposable database and a test clock; create the two tenants with `tenant create`; issue tokens for the JWT callers from the test identity provider; create `ci`'s key as alice.
2. Replay `dataset.json`, translating refs to the IDs each response returns.
3. For each expected case, call the operation as the named caller, translate refs in the response back, and compare by the case's rule.

The BDD harness (T0.11) provides the loader. Feature work uses it from T2.1 on: each slice's done-when names its golden files.

## Assumptions to confirm on approval

These follow from the glossary but are not stated there in so many words:

1. A service version's direct `sbom` dependencies are the components its SBOM's subject depends on (CycloneDX: the `dependsOn` of `metadata.component`; SPDX: `DEPENDS_ON` from the described package). Other components are reached through package edges. The SPDX mapping table itself is approved in T7.4.
2. `componentCount` counts the listed components, not the document's own subject.
3. The schedule's `date` sort uses the UTC date of the actual time when released, otherwise the planned date.
4. A dependency graph shows each package once as a node even when two revisions list it; the traversal still follows only each revision's own edges.
5. A cross-product match keeps the dependency's target as the package and adds the service version it resolves to; the graph links straight to the service version.
6. A package from a revision that is no longer current stays in the inventory with `dependentCount` 0.
