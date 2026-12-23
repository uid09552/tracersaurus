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

  @REQ-SCH-007 @ui
  Scenario: A calendar entry names its release train
    Given "orders 3.4.0" is planned for "prod" on "2027-01-25" and is a member of train "RT-2027.01"
    When I open the calendar in month view for January 2027
    Then I see "orders 3.4.0" on 25 January with the train "RT-2027.01"

  @REQ-SCH-008 @ui
  Scenario: The calendar shows release trains as bars over their days
    Given train "RT-2027.01" runs from "2027-01-04" to "2027-01-29" with 1 reached and 1 open milestone
    And train "RT-2026.12" ran from "2026-12-01" to "2026-12-19"
    When I open the calendar in month view for January 2027
    Then I see a bar for "RT-2027.01" in each of its 4 weeks
    And I see its 2 milestones on their days
    And I do not see the train "RT-2026.12"
    When I go to December 2026
    Then I see the train "RT-2026.12"

  @REQ-SCH-005 @ui
  Scenario: The month fits on one page
    Given a window of 1280 x 720
    When I open the calendar in month view for a month with 6 weeks
    Then I see all 6 weeks without scrolling

  @REQ-SCH-012 @ui
  Scenario: A day opens its services and versions
    Given "payments 2.4.0" is planned for "qa" on "2027-01-15" and not released
    When I open 15 January in the calendar
    Then a dialog shows "payments" with version "2.4.0" for "qa", marked late
    When I choose the version "2.4.0"
    Then I see its service version page

  @REQ-SCH-013 @ui
  Scenario: A user changes a release by right click
    Given I am a "user" and "payments 2.4.0" is planned for "qa" on "2027-01-15"
    When I right-click "payments 2.4.0" and choose "Change date or state"
    And I set the date to "2027-01-22" without a reason
    Then I am asked for a reason and nothing is saved
    When I give a reason and save
    Then a new plan replaces the earlier one and the calendar is read again

  @REQ-SCH-013 @ui
  Scenario: A user adds a release on an empty day
    Given I am a "user" and only the train "RT-2027.01" runs on "2027-01-21"
    When I click 21 January and choose "Add release"
    And I choose the service "payments", the version "2.5.0" and the stage "prod"
    Then "payments 2.5.0" is planned for "prod" on "2027-01-21" and is a member of "RT-2027.01"

  @REQ-SCH-013 @ui
  Scenario: A user removes a release train after a question
    Given I am a "user" and the train "RT-2027.01" is in the calendar
    When I right-click its bar and choose "Remove release train"
    Then nothing changes until I confirm
    When I confirm
    Then the train is archived and its releases stay

  @REQ-SCH-013 @ui
  Scenario: A viewer cannot change the calendar
    Given I am a "viewer"
    When I right-click a release in the calendar
    Then the menu offers only "Open version"

  @REQ-SCH-009 @ui
  Scenario: A release train opens beside the calendar
    Given a member of train "RT-2027.01" is planned for "prod" on "2027-01-15" and not released
    When I open the train "RT-2027.01" from the calendar
    Then a panel shows the train as "Delayed" with its stages and members
    And the URL records the open train

  @REQ-SCH-009 @ui
  Scenario: An unknown release train is not shown
    When I open the calendar with a train in the URL that the API answers with 404
    Then the panel shows "Release train not found"

  @REQ-SCH-010 @ui
  Scenario: The calendar filters by release train and stage
    Given "orders 3.4.0" is planned for "int" and "prod" in January 2027 and is a member of train "RT-2027.01"
    And "cart 2.0.0" is planned for "prod" in January 2027 and is in no train
    When I filter the calendar by train "RT-2027.01" and stage "prod"
    Then I see exactly the entry "orders 3.4.0" / "prod"
    And the URL records both filters

  @REQ-SCH-011 @ui
  Scenario: The shown entries are exported
    Given a service named "=cmd" has a shown entry
    When I export the calendar
    Then I get a CSV file in which that service name starts with "'="

  @REQ-SCH-014
  Scenario: An archived project leaves the calendar
    Given a project with a release train and a milestone
    When the project is archived
    Then getTimeline no longer returns that train
