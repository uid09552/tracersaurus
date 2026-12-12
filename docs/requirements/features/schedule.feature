# Status: Proposed. Approver: — (record name and date on approval). Requirements: ../schedule.md
Feature: Schedule, calendar and table

  Background:
    Given I am a "viewer" of tenant "acme"
    And today is "2027-01-20" (UTC)
    And the project "shop" has stages "int", "prod" with "prod" as release-of-record
    And the project "shop" has services "orders" and "cart"

  @REQ-SCH-001
  Scenario Outline: Late entries
    Given "orders 3.4.0" at "prod" has <history>
    When I get the schedule from "2027-01-01" to "2027-01-31"
    Then the entry "orders 3.4.0" / "prod" has late <late>

    Examples:
      | history                                                               | late  |
      | planned date "2027-01-15" and no release                              | true  |
      | planned date "2027-01-25" and no release                              | false |
      | planned date "2027-01-20" and no release                              | false |
      | planned date "2027-01-15" and release at "2027-01-15T23:59:00Z"       | false |
      | planned date "2027-01-15" and release at "2027-01-16T00:01:00Z"       | true  |
      | planned date "2027-01-15" and release at "2027-01-14T10:00:00Z"       | false |

  @REQ-SCH-001
  Scenario: A release without a planned date is never late
    Given "orders 3.4.0" was released to "prod" at "2027-01-16T09:30:00Z" without a planned date
    When I get the schedule from "2027-01-01" to "2027-01-31"
    Then the entry "orders 3.4.0" / "prod" has late false

  @REQ-SCH-002
  Scenario: Entries in the range, both ends inclusive
    Given "orders 3.4.0" is planned for "int" on "2027-01-01"
    And "orders 3.4.0" was released to "prod" at "2027-01-31T23:00:00Z"
    And "cart 2.0.0" is planned for "prod" on "2027-02-01"
    When I get the schedule from "2027-01-01" to "2027-01-31"
    Then I see exactly the entries "orders 3.4.0" / "int" and "orders 3.4.0" / "prod"
    And the entry "orders 3.4.0" / "prod" has releaseOfRecord true and projectName "shop"

  @REQ-SCH-002
  Scenario: One entry per version and stage, from live events
    Given "orders 3.4.0" was planned for "prod" on "2027-01-10", then on "2027-01-14", then released at "2027-01-16T09:30:00Z"
    When I get the schedule from "2027-01-01" to "2027-01-31"
    Then I see exactly one entry for "orders 3.4.0" / "prod"
    And it has state "released", planned date "2027-01-14" and actual time "2027-01-16T09:30:00Z"

  @REQ-SCH-003
  Scenario Outline: The schedule is filtered
    Given "orders 3.4.0" was released to "prod" at "2027-01-16T09:30:00Z"
    And "cart 2.0.0" is planned for "int" on "2027-01-18"
    When I get the schedule from "2027-01-01" to "2027-01-31" with <filter>
    Then I see exactly the entries <entries>

    Examples:
      | filter               | entries                  |
      | service "cart"       | "cart 2.0.0" / "int"     |
      | stage "prod"         | "orders 3.4.0" / "prod"  |
      | state "planned"      | "cart 2.0.0" / "int"     |

  @REQ-SCH-003
  Scenario: The schedule is sorted by date by default
    Given "orders 3.4.0" was released to "prod" at "2027-01-16T09:30:00Z"
    And "cart 2.0.0" is planned for "int" on "2027-01-05"
    When I get the schedule from "2027-01-01" to "2027-01-31"
    Then the entries are "cart 2.0.0" / "int" then "orders 3.4.0" / "prod"

  @REQ-SCH-004
  Scenario Outline: Invalid ranges are rejected
    When I get the schedule from "<from>" to "<to>"
    Then the response status is 422

    Examples:
      | from       | to         |
      | 2027-01-31 | 2027-01-01 |
      | 2027-01-01 | 2028-02-05 |

  @REQ-SCH-005 @ui
  Scenario: The calendar switches between week and month
    Given "orders 3.4.0" was released to "prod" at "2027-01-16T09:30:00Z"
    And "cart 2.0.0" is planned for "prod" on "2027-01-12" and not released
    When I open the calendar in month view for January 2027
    Then I see "orders 3.4.0" as an actual release on 16 January
    And I see "cart 2.0.0" as a planned release on 12 January marked late
    When I switch to week view
    Then the URL records the week view and the current filters

  @REQ-SCH-006 @ui
  Scenario: The table view sorts and filters
    Given 3 schedule entries for "orders" and 2 for "cart" in January 2027
    When I open the table view for January 2027 and filter the service column by "cart"
    Then the table shows 2 rows
    When I sort by date descending
    Then the rows are in descending date order
