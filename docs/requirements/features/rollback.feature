# Scenarios of REQ-EVT, REQ-BOARD, REQ-PKG, REQ-DEP and REQ-VER approved by the user, 2026-12-26
# (docs/designs/roll-back-release.md). Requirements: ../stage-events.md
Feature: Roll back a release
  A version taken back from a stage is no longer published there. Nothing is deleted.

  Background:
    Given I am a "user" of tenant "acme"
    And the project "shop" has stages "int", "prod" with "prod" as release-of-record
    And the project "shop" has service "orders"
    And "orders" has versions "2.4.0" and "2.5.0"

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
      | before                                       | action                                               |
      | it was rolled back at "2027-01-16T11:00:00Z" | I roll it back at "2027-01-16T12:00:00Z"             |
      | nothing else happened                        | I roll it back at "2027-01-16T09:00:00Z"             |
      | it was rolled back at "2027-01-16T11:00:00Z" | I correct the release time to "2027-01-16T12:00:00Z" |
      | nothing else happened                        | I release it again at "2027-01-17T09:00:00Z"         |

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

  @REQ-SCH-015
  Scenario: The schedule keeps the date of a rolled back release
    Given "orders 2.5.0" was released to "prod" at "2027-01-16T09:30:00Z"
    And "orders 2.5.0" was rolled back from "prod" at "2027-01-16T11:00:00Z"
    When I get the schedule from "2027-01-01" to "2027-01-31"
    Then the entry "orders 2.5.0" / "prod" has actualAt "2027-01-16T09:30:00Z" and rolledBackAt "2027-01-16T11:00:00Z"
