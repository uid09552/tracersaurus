# Status: Proposed. Approver: — (record name and date on approval). Requirements: ../api-docs.md
Feature: API documentation

  @REQ-DOC-001
  Scenario: The documentation shows the contract
    When I open "/swagger/"
    Then I see the operations of the API contract
    And nothing is loaded from another server

  @REQ-DOC-002
  Scenario: A visitor without a session is asked to sign in
    Given I am not signed in
    When I open "/swagger/" through the gateway
    Then I am redirected to the login
