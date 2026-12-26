# Per-stage publish mode

Status: **proposal, awaiting approval.** Nothing here is implemented. It changes the API contract, the database schema and release semantics (AGENTS.md rules 1, 2 and 9).

**Partly replaced (2026-12-26):** the `withdrawn` event is now proposed on its own, as `rolledBack`, in [roll-back-release.md](roll-back-release.md), which wins where the two differ. The modes `block` and `overwrite` remain here and must be adapted to it before they are approved. The requirement numbers REQ-EVT-011 to 014 below are then to be replaced by free ones.

## Behavior

Each stage of a project gets one setting, `publishMode`. It applies per service: "is a version of *this service* already published to *this stage*?"

A version is **published** to a stage when it has a live `released` event there and no later `withdrawn` event.

| Mode | Releasing 2.5.0 while 2.4.0 is published | Shown as published afterwards |
| --- | --- | --- |
| `add` (default, today's behavior) | accepted | 2.5.0 and 2.4.0 |
| `block` | 409, naming 2.4.0; accepted once 2.4.0 is unpublished | 2.4.0, later 2.5.0 |
| `overwrite` | accepted | 2.5.0 (latest); 2.4.0 is shown as replaced |

"Delete" in block mode is **unpublish**: a new append-only event of kind `withdrawn`, with a reason. Stage events are never deleted (REQ-EVT-010), so the history keeps that 2.4.0 was live and when. `releasedAt` does not change.

Edge cases:

* In `overwrite`, latest means the newest *recorded* release. A backdated `actualAt` still becomes the latest.
* In `overwrite`, unpublishing the latest makes the previous one the latest again.
* Changing a stage to `block` while several versions are published is allowed. New releases get 409 until none is published.
* Two releases of one service to one `block` stage at the same time: exactly one succeeds. The check locks the service row, not only the version as today.
* A correction (`supersedes`) of a version's own release is not blocked by itself.

## Requirements (to be added on approval)

* REQ-STAGE-008: a `user` sets a stage's `publishMode` to `add`, `block` or `overwrite`; a new or existing stage has `add`; a `viewer` gets 403.
* REQ-EVT-011: a `withdrawn` event needs a reason and a published version at that stage (409 otherwise).
* REQ-EVT-012: in `block`, a `released` event gets 409 while another version of the service is published to the stage; of two concurrent writers one succeeds.
* REQ-EVT-013: in `overwrite`, only the newest recorded published version is `current`; in `add`, every published version is.
* REQ-EVT-014: the staging board lists, per service and stage, all current versions, newest first.

Each gets Given/When/Then scenarios, including a cross-tenant case for `publishMode` and `withdrawn`.

## API diff: `api/openapi.yaml`

All additions. Existing clients keep working.

```diff
     Stage:
       type: object
       additionalProperties: false
-      required: [id, projectId, name, position, releaseOfRecord, archived, audit]
+      required: [id, projectId, name, position, releaseOfRecord, publishMode, archived, audit]
       properties:
         id: { $ref: '#/components/schemas/Id' }
         projectId: { $ref: '#/components/schemas/Id' }
         name: { $ref: '#/components/schemas/Name' }
         position: { type: integer, minimum: 0 }
         releaseOfRecord:
           type: boolean
           description: The stage whose actual date counts as "released" for this project. Moving the flag changes `releasedAt` of every service version in the project.
+        publishMode: { $ref: '#/components/schemas/PublishMode' }
         archived: { type: boolean }
         audit: { $ref: '#/components/schemas/Audit' }
+    PublishMode:
+      type: string
+      enum: [add, block, overwrite]
+      description: |
+        How many versions of one service can be published to the stage.
+        `add`: any number. `block`: one; a release is rejected (409) until the published version is withdrawn.
+        `overwrite`: one; a release replaces the published version as the current one.
     StageUpdate:
       type: object
       additionalProperties: false
       minProperties: 1
       properties:
         name: { $ref: '#/components/schemas/Name' }
         archived: { type: boolean }
         releaseOfRecord: { type: boolean, const: true, description: Moves the flag to this stage. }
+        publishMode: { $ref: '#/components/schemas/PublishMode' }

     StageStatus:
       properties:
         plannedDate: { type: string, format: date }
         actualAt: { $ref: '#/components/schemas/Timestamp' }
+        current:
+          type: boolean
+          description: Present when `state` is `released`. False when the version was withdrawn from the stage or replaced by a newer one.
+        withdrawnAt: { $ref: '#/components/schemas/Timestamp' }

     StagingBoard cells.items.properties:
                     latestReleased:
                       ...
+                    published:
+                      description: The current versions of the service at this stage, newest first. At most 50.
+                      type: array
+                      maxItems: 50
+                      items:
+                        type: object
+                        additionalProperties: false
+                        required: [serviceVersionId, version, actualAt]
+                        properties:
+                          serviceVersionId: { $ref: '#/components/schemas/Id' }
+                          version: { $ref: '#/components/schemas/VersionString' }
+                          actualAt: { $ref: '#/components/schemas/Timestamp' }

     StageEventKind:
       type: string
-      enum: [planned, released, skipped]
+      enum: [planned, released, skipped, withdrawn]

   recordStageEvent description:
         `supersedes` must name a live event of the same service version and stage (422 otherwise). An event that is already superseded gets 409 on a second attempt.
+        A `withdrawn` event unpublishes the version from the stage. It needs `reason` (422) and a published version (409), and leaves `releasedAt` unchanged.
+        On a stage with `publishMode: block`, a `released` event gets 409 while another version of the service is published to the stage.

   updateStage summary:
-      summary: Rename, archive or mark a stage as the release-of-record stage
+      summary: Rename or archive a stage, set its publish mode, or mark it as the release-of-record stage
```

`StageEventKind` gaining a value is the one change a strict client could notice. `api/mcp-tools.json` is regenerated: `update_stage` gains `publishMode`; no new tool, since unpublish goes through `record_stage_event`.

## Migration: `backend/migrations/2026-12-29-000000_stage_publish_mode/`

`up.sql`:

```sql
ALTER TABLE stages
  ADD COLUMN publish_mode text NOT NULL DEFAULT 'add'
  CONSTRAINT stages_publish_mode_check CHECK (publish_mode IN ('add', 'block', 'overwrite'));

ALTER TABLE stage_events DROP CONSTRAINT stage_events_kind_check;
ALTER TABLE stage_events ADD CONSTRAINT stage_events_kind_check
  CHECK (kind IN ('planned', 'released', 'skipped', 'withdrawn')) NOT VALID;
ALTER TABLE stage_events VALIDATE CONSTRAINT stage_events_kind_check;
ALTER TABLE stage_events ADD CONSTRAINT stage_events_withdrawn_check
  CHECK (kind <> 'withdrawn' OR (reason IS NOT NULL AND planned_date IS NULL AND actual_at IS NULL));
```

`down.sql` (fails on purpose if `withdrawn` events exist, because history is not deleted):

```sql
ALTER TABLE stage_events DROP CONSTRAINT stage_events_withdrawn_check;
ALTER TABLE stage_events DROP CONSTRAINT stage_events_kind_check;
ALTER TABLE stage_events ADD CONSTRAINT stage_events_kind_check
  CHECK (kind IN ('planned', 'released', 'skipped'));
ALTER TABLE stages DROP COLUMN publish_mode;
```

Both tables already have row-level security; no new table. Rollout: the current code reads an unknown event kind as `planned`, so all pods must run the new version before the first `withdrawn` event is recorded.

## UI and graphs

* Project settings, stage list: a "Published versions" select per stage: Several / One, block / One, replace.
* Version page: "Unpublish" on a published stage, asking for the reason. A blocked release shows "2.4.0 is published to prod. Unpublish it first." with a link to 2.4.0.
* Staging board: a cell lists all current versions.
* Dashboard release table: bars of replaced or withdrawn versions are grayed, with "replaced" or "unpublished" in the tooltip.
* Explore graph: a solid link from a version to a stage when it is current there, a dashed gray link when it was replaced or unpublished. Stage details list both groups.

## Out of scope

Automatic rollback, approval workflows (stage workflow engines are out of scope per AGENTS.md), and per-service overrides of the mode.
