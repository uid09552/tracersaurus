# Status: Proposed. Approver: — (record name and date on approval). Requirements: ../services.md
Feature: Services and stage rules

  Background:
    Given I am a "user" of tenant "acme"
    And the project "shop" has stages "int", "alpha", "prod"
    And the project "billing" has stages "dev", "prod"

  @REQ-SVC-001
  Scenario: A service is registered with tags and a purl
    When I register the service "orders" in "shop" with tag "team=checkout" and purl "pkg:generic/acme/orders"
    Then the response status is 201
    And the service "orders" has tag "team" with value "checkout" and purl "pkg:generic/acme/orders"

  @REQ-SVC-001
  Scenario: A service purl with a version is rejected
    When I register the service "orders" in "shop" with purl "pkg:generic/acme/orders@1.0.0"
    Then the response status is 422

  @REQ-SVC-002
  Scenario: Service names are unique within a project
    Given the service "orders" exists in "shop"
    When I register the service "orders" in "shop"
    Then the response status is 409
    When I register the service "orders" in "billing"
    Then the response status is 201

  @REQ-SVC-003
  Scenario Outline: Services are found by name and tag
    Given "shop" has services "orders" with tag "team=checkout", "order-history" with tag "team=data", and "cart" with tag "team=checkout"
    When I list services of "shop" with <filter>
    Then I see the services <result>

    Examples:
      | filter                      | result                       |
      | q "order"                   | "order-history", "orders"    |
      | name "orders"               | "orders"                     |
      | tag "team:checkout"         | "cart", "orders"             |
      | tag "team"                  | "cart", "order-history", "orders" |

  @REQ-SVC-004
  Scenario Outline: Invalid tags are rejected
    When I register the service "orders" in "shop" with <tags>
    Then the response status is 422

    Examples:
      | tags                                 |
      | tag key "Team"                       |
      | a tag value of 257 characters        |
      | 51 tags                              |

  @REQ-SVC-005
  Scenario: Stages without a rule are optional
    Given the service "orders" in "shop" has the rule "prod" mandatory
    When I get the stage rules of "orders"
    Then "int" is optional, "alpha" is optional and "prod" is mandatory

  @REQ-SVC-006
  Scenario: Stage rules are replaced as a whole
    Given the service "orders" in "shop" has the rule "prod" mandatory
    When I set the stage rules of "orders" to "alpha" mandatory
    Then "alpha" is mandatory and "prod" is optional

  @REQ-SVC-006
  Scenario: A rule for another project's stage is rejected
    Given the service "orders" exists in "shop"
    When I set the stage rules of "orders" in "shop" to the stage "dev" of "billing" mandatory
    Then the response status is 422

  @REQ-SVC-007 @ui
  Scenario: The service page shows how to add a version with a pipeline
    Given I look at a service
    Then a curl command for a new version of it is shown
    And the command takes the API key from a placeholder

  @REQ-SVC-009 @ui
  Scenario: The Services list shows where each service stands
    Given "payments 2.3.0" is released to "prod" and "payments 2.4.0" to "dev"
    When I open the Services list
    Then the line of "payments" shows "dev 2.4.0" and "prod 2.3.0"

  @REQ-SVC-009 @ui
  Scenario: A tag narrows the Services list
    Given "payments" has the tag "team" with the value "checkout"
    When I choose that tag on the Services list
    Then only services with that tag are listed

  @REQ-SVC-010 @ui
  Scenario: The service page opens with its versions
    Given I look at a service
    Then its versions are shown
    When I open "Settings"
    Then its details, tags, stage rules and API snippets are shown
    And a reload shows "Settings" again
