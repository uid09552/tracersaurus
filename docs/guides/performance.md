# Performance check

Task T9.1. `backend/crates/infrastructure/tests/performance.rs` generates data in SQL for one tenant and measures the 95th percentile of 20 calls of each key query against limits. The normal gate (`make verify`) runs it at scale 1; the workflow `performance` runs it nightly at scale 10 (`TRACERSAURUS_PERF_SCALE=10`).

Scale 1 is the stated size of one tenant: 20 projects with 100 services each, 5 versions per service, 1,000 packages, 30 package dependencies per version and one service dependency per version (the services form a binary tree, so the root has the most dependents). Each project has 4 stages; every version is planned on every stage within one year, and some versions are released on the first stage. Scale 10 is ten times that: 20,000 services, 100,000 service versions and about 3.3 million dependency rows.

| Question | Limit (p95) | Scale 1 | Scale 10 |
| --- | --- | --- | --- |
| Which service versions contain a package, direct | 500 ms | 121 ms | 169 ms |
| The same, with indirect dependents | 2 s | 258 ms | 477 ms |
| Which service versions depend on a service version, with indirect | 3 s | 207 ms | 307 ms |
| Dependency graph below a version, depth 5 | 1 s | 65 ms | 449 ms |
| The same transitive lookup, three other tenants asking at the same time | 3 s | 701 ms | **3.04 s (limit missed)** |
| Schedule of one project for one month | 2 s | 94 ms | 865 ms |
| Staging board of one project (first page) | 1 s | 86 ms | 26 ms |

Measured on a developer container with Postgres 16 and no tuning beyond the indexes of the migrations. The numbers are a record, not a promise: the limits are what the test enforces.

**Package edges (SBOM-sourced).** Each version has one current SBOM revision and two to three `package_edges`; every fifth version has an edge to package 1, so the transitive lookup of package 1 walks edges as well as direct links. With these edges the transitive package lookup measured 2.46 s at scale 10 against the 2 s limit (the numbers in the table above for that row were measured before the edges were added), and 3.04 s with three other tenants asking at the same time against 3 s. The other limits are met at ten times the scale.

**Result.** At scale 1 every limit is met. At scale 10 the transitive package lookup misses its limit once SBOM edges are in the data. T9.1 asks for index and query tuning first, and for the pgGraph and Apache AGE comparison only if tuning does not help; a person decides which comes first. The nightly workflow stays red until then, which is the point of the check. The generated data (about 100,000 versions with edges, three neighbour tenants) takes about 15 minutes to build at scale 10.

The schedule refuses a request that would examine more than 20,000 entries (`SCAN_MAX`); a whole tenant for a quarter exceeds that at scale 10, so the measured request names a project and a month. Callers of the whole tenant must narrow the range or add a filter.

Three neighbour tenants of a quarter of the size load the database while the main tenant is measured.
