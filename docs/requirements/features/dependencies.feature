# Status: Proposed. Approver: — (record name and date on approval). Requirements: ../dependencies.md
Feature: Dependencies, drill-down and graph

  Background:
    Given I am a "user" of tenant "acme"
    And the project "shop" has service "orders" with purl "pkg:generic/acme/orders" and versions "3.4.0" and "3.5.0"
    And the project "platform" has service "auth" with purl "pkg:generic/acme/auth" and version "2.1.0"

  @REQ-DEP-001
  Scenario: Transitive contents follow only the listing revision's edges
    Given "orders 3.4.0" has a current SBOM stating "express 4.18.2" depends on "qs 6.11.0"
    And "auth 2.1.0" has a current SBOM stating "express 4.18.2" depends on "debug 2.6.9"
    When I get the dependency graph of "orders 3.4.0" with depth 5
    Then the graph contains "express 4.18.2" and "qs 6.11.0"
    And the graph does not contain "debug 2.6.9"

  @REQ-DEP-001
  Scenario: Cycles end
    Given "orders 3.4.0" depends manually on "auth 2.1.0"
    And "auth 2.1.0" depends manually on "orders 3.4.0"
    When I get the dependency graph of "orders 3.4.0" with depth 10
    Then the graph has 2 nodes and 2 edges
    And truncated is false

  @REQ-DEP-001
  Scenario: Contains means the exact version
    Given "orders 3.4.0" depends manually on "pkg:npm/lodash@4.17.21"
    And "orders 3.5.0" depends manually on "pkg:npm/lodash@4.17.20"
    When I list the dependents of the package "pkg:npm/lodash@4.17.20"
    Then I see only "orders 3.5.0"

  @REQ-DEP-002
  Scenario: Linking a package is idempotent
    When I link "orders 3.4.0" to the package "pkg:npm/lodash@4.17.21"
    Then the response status is 201
    When I link "orders 3.4.0" to the package "pkg:npm/lodash@4.17.21"
    Then the response status is 200
    And "orders 3.4.0" has exactly one manual dependency

  @REQ-DEP-002
  Scenario Outline: Invalid package links are rejected
    When I link "orders 3.4.0" to the package "<purl>"
    Then the response status is 422

    Examples:
      | purl                              |
      | pkg:npm/lodash                    |
      | pkg:pypi/team/requests@2.31.0     |
      | pkg:npm/foo%zz@1.0                |

  @REQ-DEP-003
  Scenario: Linking a service version in another project
    When I link "orders 3.4.0" to the service version "auth 2.1.0"
    Then the response status is 201
    And the dependency's target is "auth 2.1.0" in project "platform"

  @REQ-DEP-003
  Scenario: A service version of another tenant cannot be linked
    Given tenant "globex" has a service version "auth 2.1.0"
    When I link "orders 3.4.0" to the "globex" service version by its ID
    Then the response status is 404

  @REQ-DEP-004
  Scenario: Removing a manual dependency
    Given "orders 3.4.0" depends manually on "pkg:npm/lodash@4.17.21"
    When I remove that dependency
    Then the response status is 204
    And "orders 3.4.0" has no dependencies

  @REQ-DEP-004
  Scenario: SBOM dependencies cannot be removed one by one
    Given "orders 3.4.0" has a current SBOM listing "pkg:npm/lodash@4.17.21"
    When I remove the sbom dependency on "lodash"
    Then the response status is 409

  @REQ-DEP-005
  Scenario: Both origins are listed
    Given "orders 3.4.0" depends manually on "pkg:npm/lodash@4.17.21"
    And "orders 3.4.0" has a current SBOM listing "pkg:npm/lodash@4.17.21" and "pkg:npm/express@4.18.2"
    When I list the dependencies of "orders 3.4.0"
    Then I see 3 dependencies
    And "lodash 4.17.21" appears once with origin "manual" and once with origin "sbom"

  @REQ-DEP-005
  Scenario: Only the current revision counts
    Given "orders 3.4.0" had an SBOM listing "pkg:npm/left-pad@1.3.0"
    And a newer SBOM listing only "pkg:npm/lodash@4.17.21" was parsed
    When I list the dependencies of "orders 3.4.0"
    Then I see "lodash 4.17.21" and not "left-pad 1.3.0"

  @REQ-DEP-006
  Scenario: The graph is cut at its caps
    Given "orders 3.4.0" has a chain of 6 package edges in its current SBOM
    When I get the dependency graph of "orders 3.4.0" with depth 3
    Then the graph has nodes at most 3 links from the root
    And truncated is true
    When I get the dependency graph of "orders 3.4.0" with depth 10 and maxNodes 4
    Then the graph has 4 nodes
    And truncated is true

  @REQ-DEP-007
  Scenario: A package matching a service purl resolves to that service version
    Given "orders 3.5.0" has a current SBOM listing "pkg:generic/acme/auth@2.1.0"
    And "auth 2.1.0" depends manually on "pkg:npm/jsonwebtoken@9.0.2"
    When I get the dependency graph of "orders 3.5.0" with depth 5
    Then the graph links "orders 3.5.0" to the service version "auth 2.1.0"
    And the graph contains "jsonwebtoken 9.0.2"

  @REQ-DEP-007
  Scenario: A first-party package without a matching version is unresolved
    Given "orders 3.5.0" has a current SBOM listing "pkg:generic/acme/auth@9.9.9"
    When I get the dependency graph of "orders 3.5.0"
    Then the node "auth 9.9.9" is a package marked unresolved

  @REQ-DEP-007
  Scenario: A package matching the purl of two services is unresolved
    Given two services have the purl "pkg:generic/acme/auth"
    And "orders 3.5.0" has a current SBOM listing "pkg:generic/acme/auth@2.1.0"
    When I get the dependency graph of "orders 3.5.0"
    Then the node "auth 2.1.0" is a package marked unresolved

  @REQ-DEP-007
  Scenario: A package matching an archived service still resolves
    Given the service "auth" is archived
    And "orders 3.5.0" has a current SBOM listing "pkg:generic/acme/auth@2.1.0"
    When I get the dependency graph of "orders 3.5.0"
    Then the graph links "orders 3.5.0" to the service version "auth 2.1.0"

  @REQ-DEP-007
  Scenario: A package that matches no service purl is not marked unresolved
    Given "orders 3.5.0" has a current SBOM listing "pkg:npm/lodash@4.17.21"
    When I get the dependency graph of "orders 3.5.0"
    Then the node "lodash 4.17.21" is a package that is not marked unresolved

  @REQ-DEP-006
  Scenario: The graph follows the package edges of the SBOM
    Given "orders 3.4.0" has a current SBOM stating "express 4.18.2" depends on "qs 6.11.0"
    When I get the dependency graph of "orders 3.4.0" with depth 5
    Then the graph links "express 4.18.2" to "qs 6.11.0"

  @REQ-DEP-008 @ui
  Scenario: Drilling down through the tree
    Given "orders 3.4.0" has a current SBOM stating "express 4.18.2" depends on "qs 6.11.0"
    When I open the dependency tree of "orders 3.4.0"
    Then I see "express 4.18.2" with an expand control
    When I expand "express 4.18.2"
    Then I see "qs 6.11.0" below it
