# Scenarios of REQ-BOARD-005 and 006 approved by the user, 2026-12-26
# (docs/designs/as-of-board.md). Requirements: ../stage-events.md
Feature: The staging board on a past date
  What was published then, by the events as they are corrected today.

  Background:
    Given I am a "user" of tenant "acme"
    And the project "shop" has stages "prod", "old-prod" with "prod" as release-of-record
    And the project "shop" has services "orders" and "cart"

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
      | request                                   |
      | asOf "yesterday"                          |
      | a cursor of the current board and an asOf |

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
