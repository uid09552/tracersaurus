# Requirements: stage events and the staging board (EVT, BOARD)

* Status: Proposed
* Approver: — (record name and date here on approval)
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))
* Scenarios: [features/stage-events.feature](features/stage-events.feature), [features/staging-board.feature](features/staging-board.feature), [features/rollback.feature](features/rollback.feature), [features/as-of-board.feature](features/as-of-board.feature), [features/as-of-board-ui.feature](features/as-of-board-ui.feature)
* Sources: README "Stages and release workflow", "Release history is append-only", [ADR 0001](../decisions/0001-domain-model.md) C1 and F2, [glossary](00-glossary.md) (Stage event, Supersede, Stage state, Staging board, Idempotency key), operations `recordStageEvent`, `listStageEvents`, `getStagingBoard`

Where ADR 0001 and the draft contract differ, these requirements follow ADR 0001; the contract follow-ups are T0.6a items 14 and 16.

| ID | Requirement |
| --- | --- |
| REQ-EVT-001 | A `user` records a `planned` event with a planned date (201). The stage state becomes `planned` with that date. A `planned` event without `plannedDate` gets 422. |
| REQ-EVT-002 | A `user` records a `released` event; `actualAt` defaults to the server time. The stage state becomes `released`. |
| REQ-EVT-003 | A `skipped` event needs a `reason` and is allowed only on a stage that is optional for the service (422 on a mandatory stage). It stores the rule in force (`requirementAtEvent`), so a later rule change leaves it valid. |
| REQ-EVT-004 | The stage state is derived from live events: a live `released` event wins, then a live `skipped` event, then the newest live `planned` event by `recordedAt`; with none the state is `notPlanned`. A live `released` event wins also after a rollback. Approved by the user, 2026-12-26. |
| REQ-EVT-005 | A correction names the event it supersedes and gives a `reason`. Only a live event of the same service version and stage can be superseded (422 otherwise); an event can be superseded once (409 on a second attempt). Any kind may supersede any kind. The superseded event stays in history with `supersededBy`. |
| REQ-EVT-006 | A second `released` event gets 409 unless the version was rolled back in between or it supersedes the first. A `skipped` event while a live `released` event exists gets 409 unless it supersedes it. Of two concurrent writers, exactly one succeeds. Approved by the user, 2026-12-26. |
| REQ-EVT-007 | `recordStageEvent` requires an `Idempotency-Key` header of 8 to 128 characters (400 without it). The same key with the same body returns the original event (200) and records nothing; the same key with a different body gets 409. |
| REQ-EVT-008 | Each event records `recordedAt`, `recordedBy` and its source: `ci` when made with an API key, `manual` when made from a logged-in session. |
| REQ-EVT-009 | Stage order is not enforced: a version may be released to a later stage before an earlier one. |
| REQ-EVT-010 | Stage events are never updated or deleted; `listStageEvents` returns the full history, superseded events included. |
| REQ-EVT-011 | A `user` takes a published version back from a stage with a `rolledBack` event and a `reason` (201; 422 without the reason). `actualAt` defaults to the server time and is not later than it (422). The stage state stays `released` with `rolledBackAt`, and `releasedAt` does not change. Approved by the user, 2026-12-26. |
| REQ-EVT-012 | The live `released` and `rolledBack` events of a version at a stage alternate by actual time, starting with `released`. An event or correction that breaks this gets 409. Of two concurrent writers, exactly one succeeds. Approved by the user, 2026-12-26. |
| REQ-EVT-013 | A rolled back version can be released again at the stage. Approved by the user, 2026-12-26. |
| REQ-BOARD-001 | On the staging board, each cell's `latestReleased` is the service version that is published to that stage and whose newest live `released` event there has the newest actual time, ties broken by the higher version in total order. Approved by the user, 2026-12-26. |
| REQ-BOARD-002 | Each cell's `nextPlanned` is the service version in state `planned` at that stage with the earliest planned date, ties broken by the lower version in total order. |
| REQ-BOARD-003 | The board has one row per active service of the project and one cell per active stage in stage order, and shows each stage's requirement for the service. |
| REQ-BOARD-004 | `latestReleased` counts only versions that are published to the stage. Approved by the user, 2026-12-26. |
| REQ-BOARD-005 | With `asOf`, the staging board shows per service and stage the version that was published at that time, by the events as corrected today, and no planned versions. A malformed time gets 400. Approved by the user, 2026-12-26. |
| REQ-BOARD-006 | With `asOf`, versions, services and stages archived since then are included when they were published at that time. Approved by the user, 2026-12-26. |
| REQ-BOARD-007 | On the staging board page a person picks a past date. The page then shows the state at the end of that day (UTC), says so, and keeps the date in the URL as `asOf`. Approved by the user, 2026-12-26. |

Releases and rollbacks are ordered by actual time, then `recordedAt`. A `released` event that supersedes a rollback, with the actual time of the release that rollback ended, takes the rollback back: both releases count as one. Design: [roll-back-release.md](../designs/roll-back-release.md).
