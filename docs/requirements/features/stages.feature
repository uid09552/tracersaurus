# Status: Proposed. Approver: — (record name and date on approval). Requirements: ../stages.md
Feature: Stages and the release-of-record stage

  Background:
    Given I am a "user" of tenant "acme"
    And the project "shop" has stages "int", "alpha", "prod" with "prod" as release-of-record
    And the project "shop" has service "orders"

  @REQ-STAGE-001
  Scenario: Stages are listed in order
    When I list the stages of "shop"
    Then I see "int", "alpha", "prod" with positions 1, 2, 3
    And only "prod" has releaseOfRecord true

  @REQ-STAGE-002
  Scenario: A stage is added
    When I add a stage "beta" to "shop"
    Then the response status is 201
    And "shop" has 4 active stages

  @REQ-STAGE-002
  Scenario: A duplicate stage name is rejected
    When I add a stage "alpha" to "shop"
    Then the response status is 409

  @REQ-STAGE-002
  Scenario: A project has at most 20 stages
    Given "shop" has 20 active stages
    When I add a stage "extra" to "shop"
    Then the response status is 422

  @REQ-STAGE-003
  Scenario: A rename keeps the stage ID and its history
    Given "orders 3.4.0" was released to "alpha" at "2027-01-10T08:00:00Z"
    And "orders" has the rule "alpha" mandatory
    When I rename the stage "alpha" to "beta"
    Then the stage keeps its ID
    And "orders 3.4.0" is released at stage "beta" at "2027-01-10T08:00:00Z"
    And "orders" has the rule "beta" mandatory

  @REQ-STAGE-004
  Scenario: Stages are reordered as a whole
    When I reorder the stages of "shop" to "alpha", "int", "prod"
    Then the response status is 200
    And listing the stages of "shop" gives "alpha", "int", "prod"

  @REQ-STAGE-004
  Scenario Outline: An incomplete stage order is rejected
    When I reorder the stages of "shop" to <order>
    Then the response status is 422
    And the stage order is unchanged

    Examples:
      | order                                  |
      | "int", "prod"                          |
      | "int", "alpha", "alpha", "prod"        |
      | "int", "alpha", "prod", a foreign stage |

  @REQ-STAGE-005
  Scenario: Moving the release-of-record flag changes past release times
    Given "orders 3.4.0" was released to "alpha" at "2027-01-10T08:00:00Z"
    And "orders 3.4.0" was released to "prod" at "2027-01-16T09:30:00Z"
    And "orders 3.4.0" has release time "2027-01-16T09:30:00Z"
    When I set releaseOfRecord on stage "alpha"
    Then only "alpha" has releaseOfRecord true
    And "orders 3.4.0" has release time "2027-01-10T08:00:00Z"

  @REQ-STAGE-005
  Scenario: A version not released at the new release-of-record stage has no release time
    Given "orders 3.5.0" was released to "prod" only
    When I set releaseOfRecord on stage "int"
    Then "orders 3.5.0" has no release time

  @REQ-STAGE-006
  Scenario: The release-of-record stage cannot be archived
    When I archive the stage "prod"
    Then the response status is 409
    And "prod" is still active

  @REQ-STAGE-007
  Scenario: An archived stage keeps history but takes no new events
    Given "orders 3.4.0" was released to "int" at "2027-01-08T10:00:00Z"
    When I archive the stage "int"
    Then listing the stages of "shop" gives "alpha", "prod"
    And the stage events of "orders 3.4.0" still include the release at "int"
    And recording a "planned" event for "orders 3.4.0" at "int" gets 422

  @REQ-STAGE-008 @ui
  Scenario: Deleting a stage in the UI asks first and archives it
    When I open the settings of "shop" and choose "Delete" on the stage "alpha"
    Then a confirmation asks whether to delete "alpha"
    When I cancel
    Then "alpha" is still listed
    When I choose "Delete" on the stage "alpha" again and confirm
    Then "alpha" is no longer listed and the stage is archived
