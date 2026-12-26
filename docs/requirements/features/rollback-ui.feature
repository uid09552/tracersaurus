# Scenarios of the UI for rolled back releases, to be run as browser tests.
# Requirements approved by the user, 2026-12-26 (docs/designs/roll-back-release.md):
# ../versions.md, ../trains.md
Feature: Rolled back releases in the UI

  @REQ-VER-014
  Scenario: A user rolls back and releases again on the version page
    Given I am a "user" of tenant "acme"
    And "orders 2.5.0" was released to "prod"
    When I open the version page of "orders 2.5.0"
    Then the stage "prod" offers "Roll back"
    When I roll it back with reason "Checkout errors"
    Then the stage "prod" shows "Rolled back" with its date and offers "Release again"

  @REQ-VER-014
  Scenario: A viewer sees the state only
    Given I am a "viewer" of tenant "acme"
    And "orders 2.5.0" was released to "prod" and then rolled back
    When I open the version page of "orders 2.5.0"
    Then the stage "prod" shows "Rolled back" with its date
    And there is neither "Roll back" nor "Release again"

  @REQ-TRN-017
  Scenario: A rolled back member does not count as done
    Given the only member "orders 2.5.0" of the release train "2027.03" was released to every stage
    And "orders 2.5.0" was rolled back from "prod"
    When I open the dashboard of the release train "2027.03"
    Then the release train is not "Released"
    And the version page of "orders 2.5.0" does not tick the step "prod"
