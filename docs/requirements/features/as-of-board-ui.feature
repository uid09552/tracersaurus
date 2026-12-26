# Scenarios of the UI for the board on a past date, to be run as browser tests.
# Requirements approved by the user, 2026-12-26 (docs/designs/as-of-board.md):
# ../stage-events.md
Feature: The staging board on a past date in the UI

  @REQ-BOARD-007
  Scenario: Look at a past date
    Given I am on the staging board of "shop"
    When I pick the date "2027-01-16"
    Then the page says "State at the end of 2027-01-16 (UTC)"
    And the planned versions are not shown
    And the URL has "asOf=2027-01-16"
    And a release entered for the date "2027-01-17" is not shown
