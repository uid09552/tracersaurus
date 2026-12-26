# Status: Proposed. Approver: — (record name and date on approval). Requirements: ../api-keys.md
Feature: API keys per person

  Background:
    Given the tenant "acme" exists
    And today is "2027-01-20" (UTC)
    And "alice" is a "user" of tenant "acme"
    And "victor" is a "viewer" of tenant "acme"

  @REQ-KEY-001
  Scenario: A key is shown once
    Given I am "alice" logged in with a JWT
    When I create an API key "ci-orders" with role "user" expiring "2027-07-01"
    Then the response status is 201
    And the response holds a key matching "trsk_<id>_<secret>"
    And listing my API keys shows "ci-orders" with its prefix and no secret

  @REQ-KEY-002
  Scenario Outline: Invalid key requests are rejected
    Given I am "<person>" logged in with a JWT
    When I create an API key "k" with <request>
    Then the response status is 422

    Examples:
      | person | request                                  |
      | alice  | role "user" and no expiry                |
      | alice  | role "user" expiring "2028-01-21"        |
      | alice  | role "user" expiring "2027-01-19"        |
      | victor | role "user" expiring "2027-03-01"        |

  @REQ-KEY-002
  Scenario: The role defaults to the caller's role
    Given I am "victor" logged in with a JWT
    When I create an API key "reader" expiring "2027-03-01" without a role
    Then the key has role "viewer"

  @REQ-KEY-003
  Scenario: People see and revoke only their own keys
    Given "alice" has an API key "ci-orders"
    And I am "victor" logged in with a JWT
    When I list my API keys
    Then I do not see "ci-orders"
    When I revoke the key "ci-orders" by its ID
    Then the response status is 404
    And "ci-orders" still works

  @REQ-KEY-004
  Scenario: A key acts as its owner
    Given "alice" has an API key with role "user"
    When a pipeline calls GET /me with that key
    Then the response has subject "alice", tenant "acme", role "user" and authMethod "apiKey"

  @REQ-KEY-004
  Scenario: A key never exceeds its owner's current role
    Given "alice" has an API key with role "user"
    And "alice" logs in again with role "viewer"
    When a pipeline creates a project with that key
    Then the response status is 403

  @REQ-KEY-004
  Scenario: A viewer key cannot write
    Given "alice" has an API key with role "viewer"
    When a pipeline creates a project with that key
    Then the response status is 403

  @REQ-KEY-005
  Scenario Outline: Unusable keys are rejected
    Given "alice" has an API key that is <state>
    When a pipeline calls GET /projects with that key
    Then the response status is 401

    Examples:
      | state                         |
      | revoked a moment ago          |
      | expired yesterday             |
      | unknown                       |
      | sent with a wrong secret      |

  @REQ-KEY-006
  Scenario Outline: A key cannot manage keys
    Given "alice" has an API key with role "user"
    When a pipeline calls <operation> with that key
    Then the response status is 403

    Examples:
      | operation      |
      | createApiKey   |
      | listApiKeys    |
      | revokeApiKey   |

  @REQ-KEY-007
  Scenario: A key's secret is never logged
    Given "alice" has an API key
    When a pipeline makes a successful call, a failing call and a call with a wrong secret using that key
    Then the logs contain the key's prefix
    And neither the logs nor any response contain the key's secret

  @REQ-KEY-009 @ui
  Scenario: The MCP configuration holds a new key
    Given I am "alice" logged in
    When I open the settings page
    Then I see the MCP client configuration with a placeholder for the key
    When I create a key "assistant"
    Then the configuration in the dialog and on the page holds that key
    When I reload the page
    Then the configuration holds the placeholder again

  @REQ-KEY-010 @ui
  Scenario: Trying the API with a new key
    Given I am "alice" logged in
    When I open the settings page
    Then the API explorer link opens "/swagger/" in a new tab
    When I create a key "explorer"
    Then the dialog has the same API explorer link
    And neither link contains the key

  @REQ-KEY-008 @ui
  Scenario: Creating and revoking a key in the settings page
    Given I am "alice" logged in
    When I open the settings page
    Then I see my name and the role "user" read-only
    When I create a key "ci-orders" with role "user" and expiry in 90 days
    Then the key is shown once with a copy button
    When I close the dialog and revoke "ci-orders" after confirming
    Then "ci-orders" is shown as revoked
