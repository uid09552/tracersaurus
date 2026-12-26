# Design: the staging board on a past date

Status: **approved by the user on 2026-12-26** ("yes, implement all three plans as designed"), being implemented. It changes the API contract and what users see (AGENTS.md rules 1 and 2). It needs [roll-back-release.md](roll-back-release.md) first: without rollbacks the past cannot be told correctly, and it reads that design's table.

## Problem

"What was live in prod on 1 March?" is a common question after an incident and in an audit. The board shows only today. `tasks.md` lists it under "later" as "as of" queries.

## Behavior

`getStagingBoard` takes an optional time, `asOf`. Without it nothing changes.

1. A cell's `latestReleased` is the version with the newest release at or before `asOf` that was not rolled back at or before `asOf`. Ties go to the higher version, as today.
2. The answer is **the past as it is known today**. Corrections and releases entered later with an earlier `actualAt` count. What the board displayed on that day is a different question; the audit log answers it.
3. `nextPlanned` is left out: a plan is a statement about the future, and a past plan would need the other kind of question.
4. What was published then is shown even if it was archived since: archived versions always count, and archived services and stages appear when they had a published version at `asOf`. `includeArchived` has no further effect.
5. Names, stage order and `requirement` are today's. Their past values are not kept completely, because the change history can be purged (ADR 0027).
6. A permanently deleted project has no past.
7. A time in the future is accepted and simply includes every release recorded so far with an actual time up to it. The current board also shows releases dated in the future; with `asOf` set to now they are left out.
8. The answer repeats `asOf`, so an exported or cached answer says what it is. A `cursor` belongs to one `asOf`; with another one it gets 400.

## Requirements (to be added on approval)

| ID | Requirement |
| --- | --- |
| REQ-BOARD-005 | With `asOf`, the staging board shows per service and stage the version that was published at that time, by the events as corrected today, and no planned versions. A malformed time gets 400. |
| REQ-BOARD-006 | With `asOf`, versions, services and stages archived since then are included when they were published at that time. |
| REQ-BOARD-007 | On the staging board page a person picks a past date. The page then shows the state at the end of that day (UTC), says so, and keeps the date in the URL as `asOf`. |

```gherkin
@REQ-BOARD-005
Scenario Outline: The version that was published at a time
  Given "orders 2.4.0" was released to "prod" at "2027-01-02T10:00:00Z"
  And "orders 2.5.0" was released to "prod" at "2027-01-16T09:30:00Z"
  And "orders 2.5.0" was rolled back from "prod" at "2027-01-16T11:00:00Z"
  When I get the staging board of "shop" as of "<time>"
  Then the cell "orders" / "prod" has latestReleased "<version>"
  Examples:
    | time                 | version |
    | 2027-01-01T00:00:00Z | nothing |
    | 2027-01-02T10:00:00Z | 2.4.0   |
    | 2027-01-16T10:00:00Z | 2.5.0   |
    | 2027-01-16T11:00:00Z | 2.4.0   |

@REQ-BOARD-005
Scenario: A correction made later counts
  Given "orders 2.4.0" was released to "prod" at "2027-01-02T10:00:00Z"
  And that release was corrected on "2027-02-01" to "2027-01-05T10:00:00Z"
  When I get the staging board of "shop" as of "2027-01-03T00:00:00Z"
  Then the cell "orders" / "prod" has no latestReleased

@REQ-BOARD-005
Scenario: Another tenant's project is not found
  Given I am a "viewer" of tenant "globex"
  When I get the staging board of "shop" of tenant "acme" as of "2027-01-03T00:00:00Z"
  Then the response status is 404

@REQ-BOARD-005
Scenario: Equal release times
  Given "orders 2.4.0" and "orders 2.4.1" were both released to "prod" at "2027-01-02T10:00:00Z"
  When I get the staging board of "shop" as of "2027-01-03T00:00:00Z"
  Then the cell "orders" / "prod" has latestReleased "2.4.1"

@REQ-BOARD-005
Scenario Outline: Requests that are refused
  When I get the staging board of "shop" with <request>
  Then the response status is 400
  Examples:
    | request                                    |
    | asOf "yesterday"                           |
    | a cursor of the current board and an asOf  |

@REQ-BOARD-006
Scenario: A stage archived since then is shown
  Given "orders 2.4.0" was released to "old-prod" at "2027-01-02T10:00:00Z"
  And the stage "old-prod" is archived today
  When I get the staging board of "shop" as of "2027-01-03T00:00:00Z"
  Then the cell "orders" / "old-prod" has latestReleased "2.4.0"

@REQ-BOARD-006
Scenario: A service archived since then is shown
  Given "cart 1.0.0" was released to "prod" at "2027-01-02T10:00:00Z"
  And the service "cart" is archived today
  When I get the staging board of "shop" as of "2027-01-03T00:00:00Z"
  Then the cell "cart" / "prod" has latestReleased "1.0.0"

@REQ-BOARD-007
Scenario: Look at a past date
  Given I am on the staging board of "shop"
  When I pick the date "2027-01-16"
  Then the page says "State at the end of 2027-01-16 (UTC)"
  And the planned versions are not shown
  And the URL has "asOf=2027-01-16"
  And a release entered for the date "2027-01-17" is not shown
```

## API diff

```diff
       operationId: getStagingBoard
+      description: |
+        With `asOf` the board shows what was published at that time, by the events as corrected today, without `nextPlanned`.
+        Versions, services and stages archived since are included when they were published then. Names and `requirement` are today's.
       parameters:
         - $ref: '#/components/parameters/IncludeArchived'
+        - name: asOf
+          in: query
+          description: Show the state at this time (RFC 3339).
+          schema: { $ref: '#/components/schemas/Timestamp' }

     StagingBoard:
         nextCursor: { type: string }
+        asOf:
+          description: The requested time. Absent on the current board.
+          allOf: [{ $ref: '#/components/schemas/Timestamp' }]
```

The MCP tool `get_staging_board` gets the same argument. No new operation or tool.

## Reading

No migration. One index lookup per cell on `stage_publications_cell_idx`:

```sql
WHERE service_id = … AND stage_id = … AND released_at <= $asOf
  AND (rolled_back_at IS NULL OR rolled_back_at > $asOf)
ORDER BY released_at DESC, sort_parseable DESC, sort_key DESC, service_version_id LIMIT 1
```

An old `asOf` skips over newer releases inside the index range condition, so the cost does not grow with them. The page of services adds archived ones that have such a row. The existing load test gets an `asOf` case with the same limit as the current board.

## UI

* The staging board gets the date picker already used for release dates, with "Today" to go back. The URL holds a plain date; the page sends the last microsecond of that day in UTC (`…T23:59:59.999999Z`), because a release entered by date is stored at midnight and must not show on the day before. Choosing today shows the current board.
* While a past date is shown, an info banner names it, and the planned entries and edit actions are hidden.
* A cell still links to the version page, which shows today's state of that version.

## Security

Read only, roles `viewer` and `user`, same tenant transaction. `asOf` is parsed as a time and bound as a parameter. No new data is exposed: every value is already in the event history of the project.

## Test-first order

Domain function "published at time" with the table above, then the use case, the database read (including ties, archived rows and paging), the API and MCP contract with a cross-tenant test, and the page.

## Not included

* The dependents lists, dependency graph and package search on a past date. "Which services in prod contained this package on 1 March" is the natural next step and can read the same table.
* What the board displayed on a past day.
