# Release trains, milestones and timeline: contract and schema proposal

* Status: Proposed (needs approval of the exact diff before `api/` or `backend/migrations/` is written)
* Decision: [ADR 0018](../decisions/0018-release-trains-and-milestones.md). Requirements: [trains.md](../requirements/trains.md).

## Why

Validation of the requirements against the release-train use case (CI pipelines report versions and stages; a release train engineer plans in a calendar and a Gantt-like view) found no grouping object, no milestones and no time span data. This proposal closes those gaps without a workflow engine.

## Contract diff (proposed, not applied)

All paths under `/api/v1`. Roles: `viewer` and `user` read; `user` writes. Problem bodies, paging, `If-Match` and `Idempotency-Key` follow [api-guidelines.md](../guardrails/api-guidelines.md).

| operationId | Method and path | Notes |
| --- | --- | --- |
| `listTrains` | `GET /projects/{projectId}/trains` | filters `q`, `includeArchived`, `from`, `to`; sort `startDate`, `endDate`, `name` |
| `putTrain` | `PUT /projects/{projectId}/trains/{name}` | idempotent create or update; 201/200; `If-Match` on update of an existing train |
| `getTrain` | `GET /trains/{trainId}` | ETag |
| `updateTrain` | `PATCH /trains/{trainId}` | `archived`, `description`, dates; `If-Match` |
| `listTrainMembers` | `GET /trains/{trainId}/members` | each item: service version summary, `stages`, `releasedAt` |
| `addTrainMember` | `PUT /trains/{trainId}/members/{serviceVersionId}` | 201/200; 409 second version of a service; 422 other project |
| `removeTrainMember` | `DELETE /trains/{trainId}/members/{serviceVersionId}` | 204 |
| `listVersionTrains` | `GET /service-versions/{serviceVersionId}/trains` | |
| `listMilestones` | `GET /trains/{trainId}/milestones` | oldest planned date first |
| `putMilestone` | `PUT /trains/{trainId}/milestones/{name}` | `kind`, `plannedDate`; idempotent |
| `recordMilestoneReached` | `POST /trains/{trainId}/milestones/{name}/reached` | `reachedAt` (default now); a change needs `If-Match` and `reason` |
| `deleteMilestone` | `DELETE /trains/{trainId}/milestones/{name}` | 204 |
| `getTimeline` | `GET /timeline` | `from`, `to` (max 400 days), `projectId`, `trainId`, `serviceId`; trains with bars, milestones, stage windows; `truncated` |

New schemas: `Train`, `TrainPut`, `TrainUpdate`, `TrainPage`, `TrainMember`, `Milestone`, `MilestonePut`, `MilestoneReached`, `Timeline`, `TimelineTrain`, `StageWindow`. The path `{name}` is percent-encoded like version strings.

MCP tools (same change, AGENTS.md rule 11): `list_trains`, `get_train`, `put_train`, `update_train`, `list_train_members`, `add_train_member`, `remove_train_member`, `list_version_trains`, `list_milestones`, `put_milestone`, `record_milestone_reached`, `delete_milestone`, `get_timeline`. Write tools need role `user`.

## Schema proposal (migration, after approval)

All tables: `tenant_id uuid NOT NULL REFERENCES tenants`, `enable_tenant_rls`, composite foreign keys that include `tenant_id`, audit columns like the existing tables.

* `release_trains (id, tenant_id, project_id, name, description, start_date date, end_date date, archived, created_*, updated_at, archive_changed_*)`, `UNIQUE (tenant_id, project_id, name)`, `CHECK (end_date >= start_date)`.
* `train_members (tenant_id, train_id, service_version_id, service_id, project_id, added_at, added_by_*)`, primary key `(train_id, service_version_id)`, `UNIQUE (train_id, service_id)` for the one-version-per-service rule, and foreign keys that make a version of another project fail.
* `train_milestones (id, tenant_id, train_id, name, kind, planned_date date, reached_at timestamptz, created_*, updated_at)`, `UNIQUE (train_id, name)`. An earlier `reached_at` of a corrected milestone stays in the audit log.

The timeline is a query over these tables and `stage_events`; nothing derived is stored.

## Order of work

1. T4.8: approve ADR 0018, `trains.md`, `trains.feature` and the glossary entries (this change).
2. T4.9: approve the contract diff and migration; trains and members, with MCP tools and cross-tenant tests.
3. T4.10: milestones.
4. T5.4: timeline read model; T5.5 UI (library chosen in T5.2 for calendar and Gantt); T4.11 UI train page.

## Open questions

* Is one project per train enough for the first release? (ADR 0018 option C is the alternative.)
* Should an API key with role `user` be allowed to record `reachedAt`? The proposal says yes, so a pipeline can mark "code freeze" when the branch is cut.
