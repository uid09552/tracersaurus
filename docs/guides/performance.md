# Performance check

Task T9.1. `backend/crates/infrastructure/tests/performance.rs` generates data in SQL for one tenant and measures the 95th percentile of 20 calls of each key query against limits. The normal gate (`make verify`) runs it at scale 1; the workflow `performance` runs it nightly at scale 10 (`TRACERSAURUS_PERF_SCALE=10`).

Scale 1 is the stated size of one tenant: 20 projects with 100 services each, 5 versions per service, 1,000 packages, 30 package dependencies per version and one service dependency per version (the services form a binary tree, so the root has the most dependents). Each project has 4 stages; every version is planned on every stage within one year, and some versions are released on the first stage. Scale 10 is ten times that: 20,000 services, 100,000 service versions and about 3.3 million dependency rows.

| Question | Limit (p95) | Scale 1 | Scale 10 |
| --- | --- | --- | --- |
| Which service versions contain a package, direct | 500 ms | 143 ms | 156 ms |
| The same, with indirect dependents (direct links and SBOM edges) | 2 s | 389 ms | 572 ms |
| The same, three other tenants asking at the same time | 3 s | 778 ms | 996 ms |
| Which service versions depend on a service version, with indirect | 3 s | 248 ms | 480 ms |
| Dependency graph below a version, depth 5 | 1 s | 98 ms | 806 ms |
| Dependencies of one version, one page (first, next, or below a package) | 100 ms | 3 ms | not measured |
| Database reads for the members of a train with 200 members | 100 ms | 37 ms | not measured |
| Schedule of one project for one month | 2 s | 37 ms | 348 ms |
| Staging board of one project (first page) | 1 s | 31 ms | 23 ms |

Every service of the measured tenant has a purl, and the tenant has at least 10,000 services, its quota. With that data the rows for package dependents (transitive), service version dependents, the graph and the dependency list were measured again for scale 1: 110 ms, 94 ms, 133 ms and 3 ms; their other figures in the table predate it.

Measured on a developer container with Postgres 16 and no tuning beyond the indexes of the migrations. The numbers are a record, not a promise: the limits are what the test enforces.

**Package edges (SBOM-sourced).** Each version has one current SBOM revision and two to three `package_edges`; every fifth version has an edge to package 1, so the transitive lookup of package 1 walks edges as well as direct links.

**Result.** All limits are met at ten times the scale, so there is no need for a flattened reverse index (T8.2), and the pgGraph and Apache AGE comparison that T9.1 asks for only when limits are missed is not needed.

**Leakproof functions.** Under row-level security PostgreSQL does not use an index through a function or cast that is not leakproof, such as `split_part` or `::uuid`, when its argument comes from another table of the query. Compute it in a sub-select: `rs.purl = (SELECT split_part(p.purl, '@', 1))`. A plan looked at as the table owner does not show this; look as `tracersaurus_app` (#263, #264).

**What tuning found.** With the SBOM edges in the data the transitive package lookup first measured 2.46 s at scale 10 (limit 2 s) and 3.04 s with three busy neighbours (limit 3 s). The cause was not the indexes but one query shape: `unnest(text[], text[]) JOIN dependencies ON d.service_version_id = u.ctx::uuid`. The service connects as a role under row-level security. Measured, not proven: under that role the planner stopped using the forward index for the join (probably because the `text`-to-`uuid` cast can raise an error and is not leakproof, so it may not be pushed below the policy) and read about 900,000 rows through the package index (246 ms for a frontier of 20 pairs; as the table owner, which bypasses the policies, the same query took 4 ms, which is why it did not show in earlier checks). Casting the arrays first (`unnest($1::text[]::uuid[], $2::text[]::uuid[])`) keeps the join on uuid columns and uses the forward index again (4 ms). The same change is made in the dependency graph. The rule for new queries: join on uuid columns, cast the arrays, not the columns.

The schedule refuses a request that would examine more than 20,000 entries (`SCAN_MAX`); a whole tenant for a quarter exceeds that at scale 10, so the measured request names a project and a month. Callers of the whole tenant must narrow the range or add a filter.

Three neighbour tenants of a quarter of the size load the database while the main tenant is measured.

## Very many versions

`backend/crates/infrastructure/tests/scale.rs` (ADR 0024) measures the everyday reads with 50 services. `make verify` runs it with 200 versions per service. The full scale, 10,000 versions per service (500,000 versions, 1.5 million stage events, 4 million history entries), is run by hand (#243). Slowest of 8 calls, debug build, measured on 2026-12-29 on a developer container:

| Read | Limit | 500,000 versions |
| --- | --- | --- |
| One version, a page of versions, services, stage events | 100 to 200 ms | 4 to 13 ms |
| Staging board of 50 services | 500 ms | 16 ms |
| Audit log and history, with and without search | 150 to 500 ms | 3 to 30 ms |
| Schedule of a service, two months | 2 s | 305 ms |
| Schedule of a project, one day | 2 s | 43 ms |
| Schedule of everything, one month | 2 s | 662 ms |
| Timeline of 200 release trains | 2 s | 810 ms |
| Release trains of a version | 150 ms | 4 ms |
| Dependents of a package everything uses, direct and transitive | 500 ms and 2 s | 245 and 240 ms |
| Transitive dependents of a version | 3 s | 38 ms |
| Dependency graph, depth 5 | 1 s | 16 ms |
| Releases of a project, one month (4,500 releases) | 2 s | 597 ms |
| Releases of a very large project, two days (4,800 releases) | 2 s | 557 ms |
| Too many releases (the 422 answer) | 2 s | 784 ms |
| One release, also one that very many depend on | 500 ms | 19 and 42 ms |

All limits are met. The stage date reads use the indexes of migration `2027-01-10-000000_stage_events_date_indexes`. At 2,000 versions per service they make the schedule of one service slower (about 50 to 200 ms), because the planner starts from the dates; at full scale it does not.

Loading the data takes about 17 minutes and 5 GB of disk:

```sh
cd backend && TRACERSAURUS_SCALE_VERSIONS=10000 scripts/with-postgres.sh \
  cargo test -p tracersaurus-infrastructure --test scale -- --nocapture
```

## Large lists in the UI

The tables are built for 100 release trains, 1000 services per project and 1000 versions per service.

* Every paged table (projects, trains, versions, schedule, staging board, used by, API keys) loads one page at a time and fetches the next page when the "Show more" button comes near the viewport. The button stays for keyboards and for browsers without `IntersectionObserver`. A cursor is fetched automatically at most once.
* The services table reads every project's services page by page (up to 2000 per project, 200 projects) and puts only 100 rows at a time into the page; the rest follows on scroll. Filter and sort work on all loaded rows.
* Pickers (services and versions of a train, services of a project, the project list) follow the cursor up to 2000 entries instead of stopping at the first page of 200.

## SBOM import

Time of one worker run, release build, 4 cores, PostgreSQL on the same machine,
measured on 2026-12-28 (#267):

| Components | All packages new | All packages known | Before (one statement per package) |
| --- | --- | --- | --- |
| 600 | 62 ms | 37 ms | about 400 ms |
| 10,000 | 1.0 s | 0.5 s | about 7.4 s |

To measure again:

```sh
cd backend && scripts/with-postgres.sh cargo test --release -p tracersaurus-infrastructure \
  --test sbom_worker measure -- --ignored --nocapture
```
