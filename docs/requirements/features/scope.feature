# Status: Proposed. Approver: — (record name and date on approval). Requirements: ../scope.md
Feature: Out of scope
  Tracersaurus is not a vulnerability scanner, a work tracker or a deployment tool.

  @REQ-SCOPE-001
  Scenario: Vulnerability sections are ignored
    Given I am a "user" of tenant "acme"
    And the project "shop" has service "orders" with version "3.4.0"
    When I upload the fixture "cyclonedx-1.6-with-vulnerabilities.json" to "orders 3.4.0"
    And the worker has processed the queue
    Then the revision is "parsed"
    And no table holds any value from the fixture's vulnerabilities section
    And no response of getSbom, listDependencies, getPackage or searchPackages contains "CVE-"
    And downloading the revision returns the file with its vulnerabilities section unchanged

  @REQ-SCOPE-001 @REQ-SCOPE-002 @REQ-SCOPE-003
  Scenario: The contract has no out-of-scope operations
    When I read api/openapi.yaml and api/mcp-tools.json
    Then no operation or tool name, path or summary mentions vulnerabilities, CVEs, creating or editing work items, deploying, promoting or rolling back
