# User guide

For people who use Tracersaurus in the browser. Operators: see [operations.md](operations.md). Pipelines: see [pipelines.md](pipelines.md). AI assistants: see [mcp.md](mcp.md).

## Getting started

Open the address your operator gave you and sign in with your organization's login. Your tenant and role come from claims in your login token ([authentication.md](authentication.md)); ask your operator if you see 403. Operators start here: [compose.md](compose.md) (local stack), [helm.md](helm.md) (Kubernetes), [configuration.md](configuration.md), [gateway.md](gateway.md), [tenants.md](tenants.md), [dev-mode.md](dev-mode.md) (local use only).

## Ideas in one minute

* A **tenant** is your organization. You only ever see its data.
* A **project** groups the **services** of one product. A **service version** (a "release" in the page names) is the unit that is released.
* **Stages** (for example test, staging, production) are defined per project. A version reaches a stage through a **stage event** with a time. Its current stage is derived from these events.
* A **release train** groups the versions that ship together; **milestones** mark dates on it.
* An **SBOM** (CycloneDX or SPDX) attached to a version lists its packages. From it Tracersaurus knows which version carries which dependency and which versions depend on each other.

## Roles

| Role | Can |
| --- | --- |
| `viewer` | Read everything in the tenant. |
| `user` | Everything a viewer can, and create or change projects, services, versions, stages, trains, SBOMs and API keys. |

## The pages

| Page | Use it to |
| --- | --- |
| Dashboard | See the release schedule of your projects as a timeline with stages and milestones. Right-click an entry to edit it or create a service or release. |
| Projects | Create projects and open their services, stages and settings. |
| Service and Versions | Create versions, write release notes and tags, record stage events, upload an SBOM, and see **Used by**: the versions that depend on this one. |
| Release trains | Plan trains, add versions, set milestones. |
| Staging board | See which version is in which stage right now. |
| Search | Find a package by name or package URL and see every service version that carries it, directly or through other packages. Use it when a vulnerability is announced elsewhere to see which versions carry the package. Tracersaurus does not match vulnerabilities itself, and the result is only as complete as the SBOMs uploaded: versions without an SBOM do not appear, and archived versions are hidden unless you ask for them. |
| Releases | List what shipped and when. |
| Settings | Create and revoke your own API keys (you do not see other users'). |

## Common tasks

* **Record a release by hand:** open the version, choose *Record stage event*, pick the stage and time. A wrong time is corrected with a new event, not by deleting the old one.
* **Attach an SBOM:** open the version, *SBOM*, choose a CycloneDX or SPDX JSON file. Progress is shown while uploading. Parsing runs in the background; the panel shows the state and any error.
* **Find what is affected by a package:** *Search*, enter the name, open the package, read the versions listed under *Dependents*.
* **Create an API key for a pipeline:** *Settings*, *New key*. The secret is shown once; copy it into your CI's secret store.

## When something is refused

| You see | Meaning |
| --- | --- |
| 401 | You are not signed in, or your token or API key is invalid or expired. |
| 403 | Your role is not allowed to do this. |
| 409 | The change conflicts with the current state, for example a version that was archived (archived versions are read-only and hidden from lists by default). |
| 429 | Too many requests, or a quota of your tenant is reached. Quotas are set by your operator ([configuration.md](configuration.md)). |
