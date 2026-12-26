# Scenarios of the UI for webhooks, to be run as browser tests.
# Requirements approved by the user, 2026-12-26 (docs/designs/webhooks.md): ../webhooks.md
Feature: Webhooks in the UI

  @REQ-WHK-010
  Scenario: The settings page
    Given the operator allows the webhook host "hooks.example.com"
    And "shop" has the webhook "relay"
    When I open the settings of "shop" as a "viewer"
    Then I see "relay" with its host and no action to change it
