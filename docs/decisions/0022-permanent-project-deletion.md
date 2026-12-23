# ADR 0022: Permanent deletion of an archived project

* Status: Proposed (accepted by merging the pull request that adds it)
* Date: 2026-12-23
* Requested by: uid09552 ("show [archived data] and fully delete them")

## Context

Projects could only be archived (REQ-PROJ-005), and stage events are append-only
(REQ-EVT-010): the application role has no `DELETE` on them. Archived projects
therefore stay forever, including projects made by mistake.

## Decision

A `user` can permanently delete a project that is already archived:
`DELETE /projects/{projectId}` with `If-Match`. It removes the project with its
stages, services, versions, stage events, release trains, milestones, sprint
schedule, dependencies and SBOMs. It cannot be undone.

* The deletion is one database function, `purge_project`, in one transaction.
  It is `SECURITY DEFINER`; row-level security stays in force and every
  statement also filters by the tenant of the transaction.
* The application role still has no `DELETE` on stage events. The triggers
  that keep SBOM files and sprint schedules let only the table owner delete.
* It refuses a project that is not archived (409), and one whose versions
  another project depends on (409): deleting would rewrite that project.
* Package records stay: they are shared between projects.
* No MCP tool: an irreversible purge is left to a person at the UI or the API.

## Consequences

Release history is no longer guaranteed to be complete for deleted projects.
The deletion is written to the audit log with the actor. Backups keep the data
until they expire.

## Alternatives

* Keep archiving only: does not meet the request.
* Give the application role `DELETE` on the history tables: any bug or
  injection could then erase history; rejected.
