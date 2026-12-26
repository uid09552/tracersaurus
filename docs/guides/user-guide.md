# User guide

For people who use Tracersaurus in the browser. Operators: see [operations.md](operations.md). Pipelines: see [pipelines.md](pipelines.md). AI assistants: see [mcp.md](mcp.md).

## Getting started

Open the address your operator gave you and sign in with your organization's login; the gateway keeps you signed in for up to 8 hours (30 minutes without use), and *Logout* in the profile menu ends the session. Your tenant and role come from claims in your login token ([authentication.md](authentication.md)); ask your operator if you see 403. Operators start here: [compose.md](compose.md) (local stack), [helm.md](helm.md) (Kubernetes), [configuration.md](configuration.md), [gateway.md](gateway.md), [tenants.md](tenants.md), [dev-mode.md](dev-mode.md) (local use only).

## Ideas in one minute

* A **tenant** is your organization. You only ever see its data.
* A **project** groups the **services** of one product. A **service version** (a "release" in the page names) is the unit that is released.
* **Stages** (for example test, staging, production) are defined per project. A version reaches a stage through a **stage event** with a time. Its current stage is derived from these events. A release can be taken back (**rolled back**, with a reason): the history keeps it, but the version no longer counts as published to that stage until it is released again.
* A **release train** groups the versions that ship together; **milestones** mark dates on it.
* An **SBOM** (CycloneDX or SPDX) attached to a version lists its packages. From it Tracersaurus knows which version carries which dependency and which versions depend on each other.

## Roles

| Role | Can |
| --- | --- |
| `viewer` | Read everything in the tenant, and manage their own API keys (with role `viewer`). |
| `user` | Everything a viewer can, and create or change projects, services, versions, stages, trains, SBOMs and API keys. |

## The pages

| Page | Use it to |
| --- | --- |
| Dashboard | See the release schedule of your projects as a timeline with stages and milestones. Right-click an entry for shortcuts to its version or service (this menu may change). |
| Projects | Create projects and open their services, stages and settings. |
| Services and versions (open a project first) | Create versions, write release notes and tags, record stage events, upload an SBOM, and see **Used by**: the versions that depend on this one. |
| Release trains (per project) | Plan trains, add versions, set milestones. |
| Staging board (per project) | See which version is in which stage right now. Pick a past date to see what was published at the end of that day (UTC), by the events as corrected today. |
| Search | Find a package by name or package URL and see every service version that carries it, directly or through other packages. Use it when a vulnerability is announced elsewhere to see which versions carry the package. Tracersaurus does not match vulnerabilities itself, and the result is only as complete as the SBOMs uploaded: versions without an SBOM do not appear, and archived versions are hidden unless you ask for them. |
| Releases | List what shipped and when, as a sortable table. |
| Calendar | See planned and released stage dates in a month or week grid. Released entries have a solid edge, planned ones a dashed edge, late ones are marked *Late*. Milestones of release trains appear as ◆ on their planned day, with the train and whether they are reached or open; a stage state filter hides them. Filters, the view and the day are in the address, so you can share it. *Show as table* opens the same range in Releases. |
| Settings | Create and revoke your own API keys (you do not see other users'). |

## Dependencies from SBOMs

A package in an SBOM whose purl is a registered service and whose version is one of that service's versions is shown as that service version, marked *service*, and you can open it further down the tree. A package that looks like one of your services but matches no single version is marked *unresolved*.

## Common tasks

* **Record a release by hand:** open the version, choose *Record event*, pick the stage and time. A wrong entry is fixed with *Amend event*; the history is kept, not deleted.
* **Attach an SBOM:** open the version, *SBOM*, choose a CycloneDX or SPDX JSON file. Progress is shown while uploading. Parsing runs in the background; the panel shows the state and any error.
* **Find what is affected by a package:** *Search*, enter the name, open the package, read the list *Service versions that contain it*; turn on *Include indirect dependents* to include versions that get it through other packages. On a version page the panel *Used by* shows who depends on it.
* **Create an API key for a pipeline:** *Settings*, *Create key*. The secret is shown once; copy it into your CI's secret store.
* **Tell another system about releases:** in the project settings, *Webhooks*, add an HTTPS address and choose the events; Tracersaurus then posts each release, rollback or correction to it, signed with a secret that is shown once (your operator has to allow the host first).

## When something is refused

| You see | Meaning |
| --- | --- |
| 401 | You are not signed in, or your token or API key is invalid or expired. |
| 403 | Your role is not allowed to do this. |
| 409 | The change conflicts with the current state, for example a version that was archived (archived versions are read-only and hidden from lists by default). |
| 429 | Too many requests, or a quota of your tenant is reached. Quotas are set by your operator ([configuration.md](configuration.md)). |
