# Design: roll back a release

Status: **approved by the user on 2026-12-26** ("yes, implement all three plans as designed"), being implemented. It changes the API contract, the database schema and release semantics (AGENTS.md rules 1, 2 and 9). It takes the `withdrawn` event out of [stage-publish-policy.md](stage-publish-policy.md), under a new name: the UI and the contract already say "withdrawn" for archived versions. The publish modes `block` and `overwrite` stay there and are not part of this.

## Problem

After a rollback the staging board is wrong. 2.5.0 was released to prod and taken back; prod runs 2.4.0 again.

* 2.4.0 cannot be released again: it has a live `released` event, so a second one gets 409 (REQ-EVT-006).
* Superseding the release of 2.5.0 says it never happened. It did.

## Behavior

A new kind of stage event, `rolledBack`: from `actualAt` on, the version is no longer published to the stage. It needs a `reason`. Nothing is deleted; the history shows both events.

A version is **published** to a stage from the time of a `released` event until the time of the next `rolledBack` event.

1. Rules look at the live (not superseded) `released` and `rolledBack` events of one version at one stage, ordered by `actualAt`, then `recordedAt`. They must alternate, starting with `released`. An event, or a correction, that would break this gets 409 and stores nothing. This one rule covers:
   * rolling back a version that is not published;
   * a second release while the version is published (today's rule, unchanged);
   * a rollback dated before its release, and a corrected release time after the rollback.
2. After a rollback the version can be released again, without `supersedes`.
3. The stage state stays `released`, because the version was released there. `actualAt` is the time of the newest live `released` event. `rolledBackAt` is added while the version is not published, and is absent otherwise.
4. `releasedAt` of the version follows `actualAt` of the release-of-record stage, so a rollback does not change it; a release after a rollback moves it.
5. `latestReleased` on the staging board counts published versions only. After rolling back 2.5.0 the cell shows 2.4.0, if that is still published.
6. `actualAt` of a `rolledBack` event defaults to the server time, like a release, and must not be later than it (422). So a stored rollback always counts at once. A `released` event may still be dated in the future, as today, and shows on the current board at once; it cannot be rolled back before its time, only superseded.
7. Corrections:
   * A wrong rollback time is corrected by a `rolledBack` event that supersedes the first.
   * A rollback that never happened is superseded by a `released` event with the same `actualAt` as the release it ended. The two releases then count as one, so the version is published without a gap and keeps its release time. This is the only case in which two releases may follow each other.
   * If the version was released again after the false rollback, that later release must be superseded first; otherwise the correction gets 409.
8. A `skipped` event still gets 409 when any live `released` event exists, unless it supersedes that event and rule 1 holds.
9. A `planned` event after a rollback is accepted, as after a release today, and does not change the state. A planned re-release is therefore not shown as `nextPlanned`.
10. The `stageId` filter of `listServiceVersionDependents` and `listPackageDependents` returns published versions only. A version replaced by a newer one still counts, as today.
11. Schedule, timeline and train windows keep the release date of a rolled back version. Schedule entries get `rolledBackAt`, so the UI can mark them.
12. A train member that is rolled back does not count as done at that stage, so the train is not "Released" and the version page does not tick the step.
13. Equal times: `recordedAt` decides. Moving a rollback to exactly the release time is accepted (the version was published for no time); moving a release to exactly the time of its rollback gets 409.

### `registerRelease` on a rolled back stage

The first row that fits applies:

| Call | Result |
| --- | --- |
| the `date` of any live `released` event of the version at the stage | records nothing, 200 (a repeated call) |
| `kind: planned` | records nothing, as for a released stage today |
| no `date`, or today's | records a new release now |
| an earlier `date` whose midnight (UTC) is after the rollback | records a new release at that time |
| any other earlier `date` | 409 `stage-already-released`, as today |

The first row also holds when the version is published again, for each of its earlier releases.

**For the approver:** a call *without* a date that is repeated after a rollback publishes the version again, because it says "released now". That is right if the pipeline really deploys and wrong for a mere retry. A pipeline that sends the date is safe on the day of its release. The alternative is to refuse such calls with 409 until a person releases the version again by hand; it was not chosen because it breaks real redeployments. The [pipelines guide](../guides/pipelines.md) will say this.

## Requirements (to be added on approval)

| ID | Requirement |
| --- | --- |
| REQ-EVT-011 | A `user` takes a published version back from a stage with a `rolledBack` event and a `reason` (201; 422 without the reason). `actualAt` defaults to the server time and is not later than it (422). The stage state stays `released` with `rolledBackAt`, and `releasedAt` does not change. |
| REQ-EVT-012 | The live `released` and `rolledBack` events of a version at a stage alternate by actual time, starting with `released`. An event or correction that breaks this gets 409. Of two concurrent writers, exactly one succeeds. |
| REQ-EVT-013 | A rolled back version can be released again at the stage. |
| REQ-BOARD-004 | `latestReleased` counts only versions that are published to the stage. |
| REQ-VER-013 | `registerRelease` without a date on a stage the version was rolled back from records a new release. A call with the date of any live release records nothing. |
| REQ-PKG-010, REQ-DEP-010 | The `stageId` filter of `listPackageDependents` (PKG) and `listServiceVersionDependents` (DEP) returns only versions that are published to the stage. |

Requirements in the schedule, trains, dashboard and versions files, with the next free ID of each:

* A schedule entry of a rolled back version has `rolledBackAt` and keeps its date.
* A rolled back train member does not count as done at the stage.
* The version page offers "Roll back" and "Release again" to a `user`; a `viewer` sees the state only.

Changed wording:

* REQ-EVT-004: "a live `released` event wins" also holds after a rollback.
* REQ-EVT-006: "at most one live `released` event per stage" becomes "a second `released` event gets 409 unless the version was rolled back in between or it supersedes the first".
* REQ-VER-011: "records no second event" gets "unless the version was rolled back in between".
* REQ-BOARD-001 and REQ-VER-006, and "Release time" in the glossary: "the live `released` event" becomes "the newest live `released` event"; on the board it must be published.
* [ADR 0001](../decisions/0001-domain-model.md) and the glossary fix "at most one live `released` event" per stage. ADR 0001 gets a dated amendment with the new rule.
* Glossary: `live` keeps its meaning, "not superseded". New terms: **Roll back** and **Published**. `latestReleased` and the stage state are defined with them.

```gherkin
@REQ-EVT-011
Scenario: Roll back a release
  Given "orders 2.5.0" was released to "prod" at "2027-01-16T09:30:00Z"
  When I record a "rolledBack" event for "orders 2.5.0" at "prod" at "2027-01-16T11:00:00Z" with reason "Checkout errors"
  Then the response status is 201
  And the stage "prod" of "orders 2.5.0" is "released" with rolledBackAt "2027-01-16T11:00:00Z"
  And releasedAt of "orders 2.5.0" is "2027-01-16T09:30:00Z"

@REQ-EVT-011
Scenario: A rollback needs a reason
  Given "orders 2.5.0" was released to "prod" at "2027-01-16T09:30:00Z"
  When I record a "rolledBack" event for "orders 2.5.0" at "prod" without a reason
  Then the response status is 422 and names "/reason"

@REQ-EVT-011
Scenario: A viewer cannot roll back
  Given I am a "viewer" of tenant "acme"
  When I record a "rolledBack" event for "orders 2.5.0" at "prod" with reason "x"
  Then the response status is 403

@REQ-EVT-011
Scenario: Another tenant cannot roll back
  Given I am a "user" of tenant "globex"
  When I record a "rolledBack" event for "orders 2.5.0" of tenant "acme" with reason "x"
  Then the response status is 404

@REQ-EVT-012
Scenario Outline: Releases and rollbacks alternate
  Given "orders 2.5.0" was released to "prod" at "2027-01-16T09:30:00Z"
  And <before>
  When <action>
  Then the response status is 409 and the history is unchanged
  Examples:
    | before                                         | action                                                     |
    | it was rolled back at "2027-01-16T11:00:00Z"     | I roll it back at "2027-01-16T12:00:00Z"                    |
    | nothing else happened                          | I roll it back at "2027-01-16T09:00:00Z"                    |
    | it was rolled back at "2027-01-16T11:00:00Z"     | I correct the release time to "2027-01-16T12:00:00Z"       |
    | nothing else happened                          | I release it again at "2027-01-17T09:00:00Z"               |

@REQ-EVT-012
Scenario: Two rollbacks at once
  Given "orders 2.5.0" was released to "prod" at "2027-01-16T09:30:00Z"
  When two "rolledBack" events are sent at the same time
  Then one gets 201 and the other gets 409

@REQ-EVT-011
Scenario: A rollback cannot be in the future
  Given it is "2027-01-16T11:00:00Z" and "orders 2.5.0" is published to "prod"
  When I roll it back at "2027-01-17T00:00:00Z"
  Then the response status is 422 and names "/actualAt"

@REQ-EVT-012
Scenario: Correct a rollback that never happened
  Given "orders 2.5.0" was released to "prod" at "2027-01-16T09:30:00Z" and rolled back
  When I supersede the rollback by a "released" event at "2027-01-16T09:30:00Z" with reason "Wrong version"
  Then the response status is 201
  And "orders 2.5.0" has no rolledBackAt at "prod" and releasedAt is "2027-01-16T09:30:00Z"

@REQ-EVT-013
Scenario: Release again after a rollback
  Given "orders 2.5.0" was released to "prod" and then rolled back
  When I record a "released" event for "orders 2.5.0" at "prod"
  Then the response status is 201
  And the stage "prod" of "orders 2.5.0" has no rolledBackAt

@REQ-BOARD-004
Scenario: The board shows the version that is published after a rollback
  Given "orders 2.4.0" was released to "prod" at "2027-01-02T10:00:00Z"
  And "orders 2.5.0" was released to "prod" at "2027-01-16T09:30:00Z"
  And "orders 2.5.0" was rolled back from "prod" at "2027-01-16T11:00:00Z"
  When I get the staging board of "shop"
  Then the cell "orders" / "prod" has latestReleased "2.4.0"

@REQ-PKG-010 @REQ-DEP-010
Scenario: A rolled back version is not among the dependents of a stage
  Given "orders 2.5.0" contains the package "log4j 2.14.1"
  And "orders 2.5.0" was released to "prod" and then rolled back
  When I list the dependents of "log4j 2.14.1" for the stage "prod"
  Then "orders 2.5.0" is not listed

@REQ-VER-013
Scenario: A pipeline releases a rolled back version again
  Given "orders 2.5.0" was released to "prod" and then rolled back
  When a pipeline registers "orders 2.5.0" for "prod" without a date
  Then the stage "prod" of "orders 2.5.0" has no rolledBackAt

@REQ-VER-013
Scenario: Repeating the call of an earlier release
  Given "orders 2.5.0" was released to "prod" on "2027-01-10", rolled back on "2027-01-12" and released on "2027-01-14"
  When a pipeline registers "orders 2.5.0" for "prod" with the date "2027-01-10"
  Then the response status is 200 and no event is recorded

@REQ-VER-013
Scenario: A retry with a date on the day of the rollback
  Given "orders 2.5.0" was released to "prod" today and then rolled back
  When a pipeline registers "orders 2.5.0" for "prod" with today's date
  Then the response status is 200 and the version stays rolled back

```

## API diff

`api/openapi.yaml`:

```diff
     StageEventKind:
       type: string
-      enum: [planned, released, skipped]
+      enum: [planned, released, skipped, rolledBack]

     StageEventCreate:
       description: |
         `planned` needs `plannedDate`. `released` takes `actualAt` (defaults to the server time).
         `skipped` needs `reason` and an optional stage. `supersedes` corrects an earlier event and needs `reason`.
+        `rolledBack` needs `reason` and takes `actualAt` (defaults to the server time): from then on the version is not published to the stage.

     StageStatus:
         actualAt: { $ref: '#/components/schemas/Timestamp' }
+        rolledBackAt:
+          description: Set while a released version is rolled back from the stage. `state` stays `released`.
+          allOf: [{ $ref: '#/components/schemas/Timestamp' }]

     ScheduleEntry:
         actualAt: { $ref: '#/components/schemas/Timestamp' }
+        rolledBackAt:
+          description: As on `StageStatus`.
+          allOf: [{ $ref: '#/components/schemas/Timestamp' }]

     StagingBoard ... latestReleased:
-      description: Newest version released to this stage, if any.
+      description: The version most recently released to this stage and not rolled back, if any.

   recordStageEvent description, and one example:
+        A `rolledBack` event ends a release (a rollback). Releases and rollbacks of a version at a stage alternate by actual time; an event that breaks this gets 409.
+        After a rollback the version can be released again.
+              rollBack:
+                value: { stageId: 3f0c9a52-5b1d-4b5e-8f0a-1c2d3e4f5a6b, kind: rolledBack, reason: Checkout errors }

   registerRelease description:
+        A version that was rolled back from the stage is released again by a call without `date` or with today's.

   listServiceVersionDependents and listPackageDependents, `stageId`:
-          description: Only service versions that were released to this stage.
+          description: Only service versions that are published to this stage (released and not rolled back).
```

`api/mcp-tools.json`: `record_stage_event` gets the new kind and description. No new operation or tool. A strict client can notice the new enum value and the new optional fields, so the breaking-change check will ask for the label `api-breaking-approved`, as it did for the version rule.

## Database

Migration `2027-01-06-000000_stage_rollback`, expand only:

1. `stage_events`: the `kind` check accepts `rolledBack`; a new check asks for `reason` and `actual_at` and no `planned_date` on it. Added `NOT VALID`, then validated.
2. New derived table `stage_publications`, following [ADR 0024](../decisions/0024-current-stage-status.md): one row per period in which a version is published.

   ```sql
   CREATE TABLE stage_publications (
     tenant_id          uuid        NOT NULL REFERENCES tenants (id),
     service_id         uuid        NOT NULL,
     service_version_id uuid        NOT NULL,
     stage_id           uuid        NOT NULL,
     released_at        timestamptz NOT NULL,
     rolled_back_at       timestamptz,
     event_id           uuid        NOT NULL,
     sort_parseable     boolean     NOT NULL,
     sort_key           text        NOT NULL COLLATE "C",
     archived           boolean     NOT NULL,
     PRIMARY KEY (event_id),
     FOREIGN KEY (tenant_id, service_version_id)
       REFERENCES service_versions (tenant_id, id) ON DELETE CASCADE,
     FOREIGN KEY (tenant_id, stage_id) REFERENCES stages (tenant_id, id) ON DELETE CASCADE
   );
   SELECT enable_tenant_rls('stage_publications');
   REVOKE INSERT, UPDATE, DELETE ON stage_publications FROM tracersaurus_app;
   CREATE INDEX stage_publications_cell_idx ON stage_publications
     (tenant_id, service_id, stage_id, released_at DESC, sort_parseable DESC, sort_key DESC, service_version_id);
   CREATE INDEX stage_publications_pair_idx ON stage_publications (service_version_id, stage_id);
   ```

3. `refresh_stage_status` is replaced: it ignores `rolledBack` events, takes the newest live `released` event by actual time, and rewrites the pair's rows in `stage_publications` (`lead(actual_at)` over the ordered events is the end of a period; of two releases with the same time one counts). The trigger for archived versions updates both tables.
4. The table is filled from existing events in one statement.

The current board reads `latestReleased` from `stage_publications` where `rolled_back_at IS NULL`, instead of `stage_status`; `stage_status` keeps serving `nextPlanned`. The domain function stays the source of the rules, and the test that compares it with the trigger covers the new table.

`down.sql` drops the table and restores the function and the check. It fails when `rolledBack` events exist, because history is not deleted.

**Rollout.** Old code reads an unknown kind as `planned`. All pods must run the new version before the first rollback; the Helm notes say so. On a very large database, filling the table takes about as long as the migration of ADR 0024 did.

This extends ADR 0024 and adds no technology or boundary, so ADR 0024 gets a dated note and no new one.

## UI

* Version page: a stage the version is published to has "Roll back". The dialog asks for the reason and the time (now by default). A rolled back stage shows "Rolled back" with its date and offers "Release again".
* Release calendar, timeline and version list: a rolled back release keeps its place, is muted with the theme's weak color and says "rolledBack" in its text and tooltip, so color is not the only sign.
* Explore: the link from a rolled back version to its stage is dashed.
* A `viewer` sees the state and no actions.

## Security

* `recordStageEvent` keeps its role (`user`), tenant and object checks; both cross-tenant tests are extended.
* The new table has `tenant_id`, forced row-level security and no write rights for the application role.
* The reason is user text: 1 to 1000 characters, shown as text, and in the change history like other reasons.

## Test-first order

1. Domain: periods from events (alternation, ties, superseded events, corrections); `derive_status` with `rolledBackAt`.
2. Use cases against the in-memory repository: each row of the tables above.
3. Database: checks, trigger against the domain function with random histories, two concurrent rollbacks, permanent project deletion, down migration; for `stage_publications` directly: another tenant reads no rows and the application role cannot write.
4. API and MCP contract, role and cross-tenant tests; then the UI logic and end-to-end tests.

## Not included

Automatic rollback, publish modes, and rolling back from several stages in one call.
