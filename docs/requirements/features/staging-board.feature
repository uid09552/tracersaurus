# Status: Proposed. Approver: — (record name and date on approval). Requirements: ../stage-events.md
Feature: Staging board
  Which service version is on which stage.

  Background:
    Given I am a "viewer" of tenant "acme"
    And the project "shop" has stages "int", "prod" with "prod" as release-of-record
    And the project "shop" has services "orders" and "cart"

  @REQ-BOARD-001
  Scenario: The newest release wins
    Given "orders 3.3.0" was released to "prod" at "2027-01-02T10:00:00Z"
    And "orders 3.4.0" was released to "prod" at "2027-01-16T09:30:00Z"
    When I get the staging board of "shop"
    Then the cell "orders" / "prod" has latestReleased "3.4.0"

  @REQ-BOARD-001
  Scenario: A rollback to an older version shows the older version
    Given "orders 3.4.0" was released to "int" at "2027-01-10T08:00:00Z"
    And "orders 3.3.1" was released to "int" at "2027-01-11T08:00:00Z"
    When I get the staging board of "shop"
    Then the cell "orders" / "int" has latestReleased "3.3.1"

  @REQ-BOARD-001
  Scenario: Equal release times are broken by the higher version
    Given "orders 3.4.0" and "orders 3.4.1" were both released to "int" at "2027-01-10T08:00:00Z"
    When I get the staging board of "shop"
    Then the cell "orders" / "int" has latestReleased "3.4.1"

  @REQ-BOARD-001
  Scenario: A superseded release does not count
    Given "orders 3.5.0" was released to "prod" at "2027-01-20T08:00:00Z" as event E1
    And "orders 3.4.0" was released to "prod" at "2027-01-16T09:30:00Z"
    And E1 was superseded by a "planned" event on "2027-02-01"
    When I get the staging board of "shop"
    Then the cell "orders" / "prod" has latestReleased "3.4.0"
    And the cell "orders" / "prod" has nextPlanned "3.5.0" on "2027-02-01"

  @REQ-BOARD-002
  Scenario: The earliest planned version is next, ties broken by the lower version
    Given "cart 2.1.0" is planned for "prod" on "2027-03-01"
    And "cart 2.0.1" is planned for "prod" on "2027-03-01"
    And "cart 2.2.0" is planned for "prod" on "2027-02-15"
    When I get the staging board of "shop"
    Then the cell "cart" / "prod" has nextPlanned "2.2.0" on "2027-02-15"
    When "cart 2.2.0" is released to "prod"
    Then the cell "cart" / "prod" has nextPlanned "2.0.1" on "2027-03-01"

  @REQ-BOARD-003
  Scenario: The board has a row per active service and a cell per active stage
    Given the service "legacy" in "shop" is archived
    And "orders" has the rule "prod" mandatory
    When I get the staging board of "shop"
    Then the board has rows "cart" and "orders"
    And each row has cells "int", "prod" in that order
    And the cell "orders" / "prod" shows requirement "mandatory"
    And the cell "cart" / "prod" shows requirement "optional"
