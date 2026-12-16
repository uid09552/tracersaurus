# Cross-tenant harness

Task T1.8 ([#24](https://github.com/uid09552/tracersaurus/issues/24)). The test `backend/crates/api/tests/cross_tenant.rs` proves that no operation shows one tenant's data to another ([security.md](../guardrails/security.md) item 2).

It reads every operation (`operationId`) from `api/openapi.yaml` and needs one fixture for each:

| Fixture | Meaning | What the harness checks |
| --- | --- | --- |
| `CallerOnly` | The answer depends only on the caller (`/me`). | A caller of tenant B gets B's data and nothing of tenant A's. |
| `Pending("T2.1")` | The route is not built yet; the string is the task that builds it. | The route must **not** exist. |
| `Resource` (added with the first resource operation) | An operation on an id in the path. | Seed in tenant A, call with a tenant B token, expect 404 (403 where the spec says so). |

The build fails when

* an operation in the spec has no fixture, or a fixture names an operation that is not in the spec;
* a route exists for a `Pending` operation: write its real fixture;
* a checked operation has no route;
* a route is not in the spec.

So a new operation cannot be added to the spec or the router without deciding how its tenant isolation is tested. The test `mcp_tools_never_reach_another_tenants_data` does the same for the MCP tools in `api/mcp-tools.json` (T8b.8): each tool whose route is mounted in the harness is called as a second tenant with the first tenant's real ids and must neither succeed nor show its data. The tools of packages, SBOMs and dependencies are not mounted there and are listed in the test, so a new tool without a probe fails the build.

The test reads the YAML spec with `serde_norway`, a dev-dependency of the `api` crate only.
