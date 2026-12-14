# Status: Proposed. Approver: — (record name and date on approval). Requirements: ../trains.md
Feature: Release trains, milestones and timeline

  Background:
    Given I am a "user" of tenant "acme"
    And today is "2027-02-10" (UTC)
    And the project "shop" has stages "int", "prod" with "prod" as release-of-record
    And the project "shop" has services "orders" and "cart"

  @REQ-TRN-001
  Scenario: A pipeline creates a train and repeats the call
    When I put the train "2027.03" in "shop" from "2027-02-01" to "2027-03-31"
    Then the response status is 201
    When I put the train "2027.03" in "shop" from "2027-02-01" to "2027-03-31"
    Then the response status is 200
    And the train "2027.03" has not changed

  @REQ-TRN-001
  Scenario: The end must not be before the start
    When I put the train "2027.03" in "shop" from "2027-03-31" to "2027-02-01"
    Then the response status is 422
    And the problem points at "/endDate"

  @REQ-TRN-001
  Scenario: A viewer cannot write
    Given I am a "viewer" of tenant "acme"
    When I put the train "2027.03" in "shop" from "2027-02-01" to "2027-03-31"
    Then the response status is 403

  @REQ-TRN-004 @REQ-TRN-006
  Scenario: Members show their stage status
    Given the train "2027.03" in "shop"
    And "orders 3.4.0" was released to "prod" at "2027-02-05T09:00:00Z"
    And "cart 1.2.0" has a planned date "2027-02-20" at "int"
    When I add "orders 3.4.0" and "cart 1.2.0" to the train "2027.03"
    And I list the members of the train "2027.03"
    Then "orders 3.4.0" has release time "2027-02-05T09:00:00Z"
    And "cart 1.2.0" has stage "int" in state "planned"

  @REQ-TRN-004
  Scenario: Adding a member twice is a no-op
    Given the train "2027.03" in "shop" with member "orders 3.4.0"
    When I add "orders 3.4.0" to the train "2027.03"
    Then the response status is 200

  @REQ-TRN-004
  Scenario: A version of another project is refused
    Given the project "other" has the service "billing" with version "1.0.0"
    And the train "2027.03" in "shop"
    When I add "billing 1.0.0" to the train "2027.03"
    Then the response status is 422

  @REQ-TRN-005
  Scenario: One version per service
    Given the train "2027.03" in "shop" with member "orders 3.4.0"
    When I add "orders 3.5.0" to the train "2027.03"
    Then the response status is 409
    And the problem names "orders 3.4.0"
    When I remove "orders 3.4.0" from the train "2027.03"
    And I add "orders 3.5.0" to the train "2027.03"
    Then the response status is 201

  @REQ-TRN-007
  Scenario: A version lists its trains
    Given the trains "2027.03" and "2027.04" in "shop" both with member "orders 3.4.0"
    When I list the trains of "orders 3.4.0"
    Then I see "2027.03" and "2027.04"

  @REQ-TRN-003
  Scenario: An archived train takes no members
    Given the train "2027.03" in "shop" is archived
    When I add "orders 3.4.0" to the train "2027.03"
    Then the response status is 409

  @REQ-TRN-008
  Scenario: A milestone is created by name, repeatedly
    Given the train "2027.03" in "shop"
    When I put the milestone "Code freeze" of kind "code-freeze" planned "2027-03-01" in the train "2027.03"
    Then the response status is 201
    When I put the milestone "Code freeze" of kind "code-freeze" planned "2027-03-01" in the train "2027.03"
    Then the response status is 200

  @REQ-TRN-009 @REQ-TRN-010
  Scenario Outline: Milestone state and late flag
    Given the milestone "Code freeze" planned "<planned>" in the train "2027.03"
    And it <history>
    When I get the milestone
    Then its state is "<state>" and late is <late>

    Examples:
      | planned    | history                                      | state   | late  |
      | 2027-02-01 | has not been reached                         | open    | true  |
      | 2027-02-20 | has not been reached                         | open    | false |
      | 2027-02-10 | has not been reached                         | open    | false |
      | 2027-02-05 | was reached at "2027-02-05T16:00:00Z"        | reached | false |
      | 2027-02-05 | was reached at "2027-02-06T00:01:00Z"        | reached | true  |

  @REQ-TRN-009
  Scenario: Changing the reached time needs a reason
    Given the milestone "Code freeze" in the train "2027.03" was reached at "2027-02-05T16:00:00Z"
    When I record it reached at "2027-02-06T10:00:00Z" without a reason
    Then the response status is 422
    When I record it reached at "2027-02-06T10:00:00Z" with the reason "wrong day"
    Then its reached time is "2027-02-06T10:00:00Z"

  @REQ-TRN-011
  Scenario: The timeline gives bars, milestones and stage windows
    Given the train "2027.03" in "shop" from "2027-02-01" to "2027-03-31" with members "orders 3.4.0" and "cart 1.2.0"
    And "orders 3.4.0" at "int" has planned date "2027-02-08"
    And "cart 1.2.0" at "int" has planned date "2027-02-15"
    And the milestone "Code freeze" planned "2027-03-01" in the train "2027.03"
    When I get the timeline from "2027-02-01" to "2027-03-31"
    Then the train "2027.03" has bar "2027-02-01" to "2027-03-31"
    And its stage window at "int" is "2027-02-08" to "2027-02-15"
    And its stage window at "prod" is empty
    And it has the milestone "Code freeze" on "2027-03-01"

  @REQ-TRN-012
  Scenario Outline: The timeline range is limited
    When I get the timeline from "<from>" to "<to>"
    Then the response status is <status>

    Examples:
      | from       | to         | status |
      | 2027-01-01 | 2027-12-31 | 200    |
      | 2027-03-01 | 2027-02-01 | 422    |
      | 2027-01-01 | 2028-03-01 | 422    |

  @REQ-TRN-002 @REQ-TRN-015
  Scenario: Another tenant sees nothing
    Given the train "2027.03" in "shop"
    And I am a "user" of tenant "globex"
    When I get the train "2027.03" of "acme"
    Then the response status is 404
    And the timeline for tenant "globex" has no trains

  @REQ-TRN-013 @ui
  Scenario: The timeline is a Gantt-like view with a table alternative
    Given the train "2027.03" in "shop" from "2027-02-01" to "2027-03-31"
    And the milestone "Code freeze" planned "2027-02-10" and not reached
    When I open the timeline for February and March 2027 filtered to the project "shop"
    Then I see the bar of "2027.03" from 1 February to 31 March
    And I see the marker "Code freeze" on 10 February marked late
    And I see the stage windows of its members and a line for today
    And the URL records the range and the filter
    When I switch to the table alternative
    Then the same trains and milestones are listed as rows

  @REQ-TRN-014 @ui
  Scenario: The train page shows members and milestones and offers the actions to a user
    Given the train "2027.03" in "shop" with member "orders 3.4.0" and the milestone "Code freeze"
    When I open the train page as a "user"
    Then I see the dates, "orders 3.4.0" with its stage status and "Code freeze" with its state
    And I can add and remove members and record the milestone as reached
    When I open the train page as a "viewer"
    Then I see the same data and none of the actions

  @REQ-TRN-016
  Scenario: The contract has no gates, deployments or cross-project trains
    When I read api/openapi.yaml
    Then no train operation blocks a promotion, deploys, orders milestones by dependency or accepts members of another project
