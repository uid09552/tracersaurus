# Scenarios of REQ-WHK approved by the user, 2026-12-26 (docs/designs/webhooks.md).
# Requirements: ../webhooks.md
Feature: Webhooks for releases

  Background:
    Given the operator allows the webhook host "hooks.example.com"
    And I am a "user" of tenant "acme" in a session

  @REQ-WHK-001 @REQ-WHK-002
  Scenario: Create a webhook
    When I create the webhook "relay" for "https://hooks.example.com/t/abc" in "shop"
    Then the response status is 201 with a secret starting with "whsec_"
    And listing the webhooks shows the host "hooks.example.com" and neither the address nor the secret

  @REQ-WHK-001
  Scenario Outline: Who cannot create a webhook
    Given I am <caller>
    When I create a webhook in "shop" of tenant "acme"
    Then the response status is <status>
    Examples:
      | caller                               | status |
      | a "viewer" of tenant "acme"          | 403    |
      | a pipeline with an API key of "acme" | 403    |
      | a "user" of tenant "globex"          | 404    |

  @REQ-WHK-003
  Scenario Outline: Refused addresses
    When I create a webhook for "<address>"
    Then the response status is 422 and names "/url"
    Examples:
      | address                          |
      | http://hooks.example.com/x       |
      | https://other.example.net/x      |
      | https://user@hooks.example.com/x |
      | https://169.254.169.254/latest   |
      | https://hooks.example.com:8443/x |

  @REQ-WHK-004
  Scenario: A release is delivered once
    Given an active webhook for "release.recorded" in "shop"
    When a pipeline registers "orders 2.5.0" for "prod" twice
    Then one delivery of type "release.recorded" is stored

  @REQ-WHK-004
  Scenario Outline: The type of a delivery
    Given an active webhook for all types in "shop"
    And "orders 2.5.0" was released to "prod"
    When I <action>
    Then one more delivery is stored, of type "<type>"
    Examples:
      | action                                     | type               |
      | roll it back                               | release.rolledBack |
      | correct its release time                   | release.corrected  |
      | supersede its release with a planned event | release.corrected  |

  @REQ-WHK-003
  Scenario: Webhooks are off
    Given the operator allows no webhook host
    When I create a webhook in "shop"
    Then the response status is 409 with the problem type "webhooks-disabled"

  @REQ-WHK-001
  Scenario: The sixth webhook
    Given "shop" has 5 webhooks
    When I create a webhook in "shop"
    Then the response status is 409

  @REQ-WHK-009
  Scenario: A deleted project leaves no webhooks
    Given "shop" is archived and has a webhook with deliveries
    When the project is deleted for good
    Then its webhooks, deliveries and their jobs are gone
