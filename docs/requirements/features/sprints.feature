# Status: Approved in the sprint design session. Requirements: ../sprints.md
Feature: Project sprint schedules

  @REQ-SPR-001
  Scenario: Create a bounded sprint schedule
    Given project "shop" has no sprint schedule
    When a user creates sprint 4 starting "2027-01-06" with a 3-week cycle for 1 month
    Then "2027-01-06" through "2027-01-26" are sprint 4
    And "2027-01-27" through "2027-02-05" are sprint 5
    And "2027-02-06" has no sprint
    And a viewer can read the schedule but cannot create it

  @REQ-SPR-002
  Scenario: Extend a clipped sprint after expiry
    Given sprint 4 starts "2027-01-06" with a 3-week cycle and exclusive horizon "2027-02-06"
    And today is "2027-02-07" (UTC)
    When a user extends the exclusive horizon to "2027-03-06"
    Then "2027-02-06" through "2027-02-16" are sprint 5
    And sprint 6 starts "2027-02-17"
    And previously labelled dates keep their labels

  @REQ-SPR-003
  Scenario: Adjust a future sprint boundary
    Given today is "2027-01-10" (UTC)
    And sprint 4 starts "2027-01-06" with a 3-week cycle and exclusive horizon "2027-02-06"
    When a user adjusts the cycle to 2 weeks from "2027-01-27" for 1 month
    Then "2027-01-26" is sprint 4
    And "2027-01-27" through "2027-02-09" are sprint 5
    And sprint 6 starts "2027-02-10"
    And "2027-02-27" has no sprint

  @REQ-SPR-003
  Scenario Outline: An invalid adjustment boundary is rejected
    Given today is "2027-01-10" (UTC)
    And sprint 4 starts "2027-01-06" with a 3-week cycle and exclusive horizon "2027-02-06"
    When a user adjusts the cycle at "<boundary>"
    Then the response status is 422
    And the schedule is unchanged

    Examples:
      | boundary   |
      | 2027-01-06 |
      | 2027-01-10 |
      | 2027-01-20 |
      | 2027-02-06 |

  @REQ-SPR-004
  Scenario: Concurrent schedule changes do not overwrite each other
    Given two users read the same project sprint schedule and ETag
    When both users change the schedule with that ETag
    Then the first change succeeds and the second returns 412
    And a change with no ETag returns 428

  @REQ-SPR-004
  Scenario Outline: Another tenant's project is inaccessible
    Given project "other" belongs to another tenant and has a sprint schedule
    When a user accesses its sprint schedule through "<interface>"
    Then the response status is 404
    And the other tenant's schedule is unchanged

    Examples:
      | interface |
      | REST      |
      | MCP       |

  @REQ-SPR-005 @ui
  Scenario: A calendar week intersects two sprints
    Given sprint 4 starts "2027-01-06" with a 3-week cycle
    When either dashboard timeline shows the week "2027-01-25" through "2027-01-31"
    Then the week header and accessible text show sprint 4 for "2027-01-25" through "2027-01-26"
    And they show sprint 5 for "2027-01-27" through "2027-01-31"

  @REQ-SPR-006 @ui
  Scenario: Each item's project determines its labels
    Given two projects have different sprint numbers on the same date
    When their trains appear in the calendar and their entries appear in the release-schedule table
    Then the calendar shows a sprint band for each project above the week
    And each date in the table uses its own project's sprint label
    And a date without a configured sprint has no label

  @REQ-SPR-006 @REQ-SPR-008 @ui
  Scenario: A failed schedule read can be retried
    Given loading a project's sprint schedule fails with traceId "abc123"
    When I view its train or schedule date
    Then the date remains visible and a partial-data error shows traceId "abc123"
    When I retry and the schedule loads
    Then the error clears and the sprint labels appear

  @REQ-SPR-007
  Scenario: MCP follows REST role and validation rules
    Given a viewer lists MCP tools
    Then the viewer sees "get_sprint_schedule" but not "change_sprint_schedule"
    And a direct call to "change_sprint_schedule" is denied
    When a user submits invalid fields through MCP
    Then the change is rejected
    And a valid create, extension or adjustment uses the same result and ETag rules as REST

  @REQ-SPR-008 @ui
  Scenario: Preview and cancel a future adjustment
    Given a user has entered an adjustment in project settings
    When the user previews the adjustment
    Then a confirmation shows the old and new horizons
    When the user cancels
    Then the schedule is unchanged

  @REQ-SPR-008 @ui
  Scenario: Preserve unsaved intent after a conflict
    Given a user has entered an adjustment using a stale ETag
    When saving fails with status 412
    Then the user can reload the current schedule without silently discarding the entered adjustment

  @REQ-SPR-009
  Scenario: An archived project cannot be changed
    Given an archived project has a sprint schedule and a current ETag
    When a user changes its sprint schedule
    Then the response status is 409
    And the schedule is unchanged

  @REQ-SPR-009
  Scenario Outline: Invalid schedule changes leave the schedule unchanged
    Given a project has a sprint schedule
    When a user submits a schedule change with <problem>
    Then the change is rejected
    And the schedule is unchanged

    Examples:
      | problem                       |
      | invalid fields                |
      | date or sprint-number overflow |
      | a 129th retained segment      |

  @REQ-SPR-009
  Scenario Outline: Calendar month arithmetic clamps the day
    Given a project has no sprint schedule
    When a user creates a schedule starting "<start>" for 1 month
    Then the exclusive horizon is "<end>"

    Examples:
      | start      | end        |
      | 2027-01-31 | 2027-02-28 |
      | 2028-01-31 | 2028-02-29 |
