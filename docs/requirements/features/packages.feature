# Status: Proposed. Approver: — (record name and date on approval). Requirements: ../packages.md
Feature: Packages and dependents

  Background:
    Given I am a "user" of tenant "acme"
    And the project "shop" has stages "int", "prod" with "prod" as release-of-record
    And the project "shop" has services "orders" and "cart"

  @REQ-PURL-001
  Scenario: Purls are stored normalized
    When I link "orders 3.4.0" to the package "pkg:pypi/Django_package@1.11.1"
    Then the package's purl is "pkg:pypi/django-package@1.11.1"

  @REQ-PURL-002
  Scenario: Purls that differ only in qualifiers are one package
    Given "orders 3.4.0" has a current SBOM listing "pkg:npm/lodash@4.17.21?package-id=abc"
    And "cart 2.0.0" has a current SBOM listing "pkg:npm/lodash@4.17.21"
    When I search packages by purl "pkg:npm/lodash@4.17.21"
    Then I see exactly one package, with dependentCount 2

  @REQ-PURL-002
  Scenario: A component without a purl gets a fallback key
    Given "orders 3.4.0" has a current SBOM listing a component of type "library" named "left-pad" version "1.3.0" without a purl
    When I search packages by name "left-pad"
    Then I see a package with key "nopurl:library/left-pad@1.3.0" marked as having no purl

  @REQ-PKG-001
  Scenario Outline: Packages are searched
    Given the tenant has packages "pkg:npm/lodash@4.17.21", "pkg:npm/lodash@4.17.20", "pkg:npm/lodash.merge@4.6.2" and "pkg:cargo/serde@1.0.200"
    When I search packages with <query>
    Then I see the packages <result>

    Examples:
      | query                          | result                                                   |
      | purl "pkg:npm/lodash"          | "lodash 4.17.20", "lodash 4.17.21"                       |
      | q "lodash"                     | "lodash 4.17.20", "lodash 4.17.21", "lodash.merge 4.6.2" |
      | type "cargo"                   | "serde 1.0.200"                                          |
      | q "lodash" and version "4.17.21" | "lodash 4.17.21"                                       |

  @REQ-PKG-002
  Scenario: Package detail
    Given "orders 3.4.0" and "cart 2.0.0" each have a current SBOM listing "pkg:npm/lodash@4.17.21" with license "MIT"
    When I get the package "pkg:npm/lodash@4.17.21"
    Then it has type "npm", name "lodash", version "4.17.21", licenses "MIT" and dependentCount 2

  @REQ-PKG-003
  Scenario: Direct dependents by default, with release times
    Given "orders 3.4.0" was released to "prod" at "2027-01-16T09:30:00Z"
    And "orders 3.4.0" has a current SBOM listing "pkg:npm/express@4.18.2" depending on "pkg:npm/qs@6.11.0"
    And "cart 2.0.0" has a current SBOM listing "pkg:npm/qs@6.11.0"
    When I list the dependents of "pkg:npm/qs@6.11.0"
    Then I see only "cart 2.0.0", direct
    When I list the dependents of "pkg:npm/qs@6.11.0" with transitive true
    Then I see "cart 2.0.0" direct and "orders 3.4.0" transitive with path "orders", "express", "qs"
    And "orders 3.4.0" has releasedAt "2027-01-16T09:30:00Z"

  @REQ-PKG-003
  Scenario: Dependents filtered by stage
    Given "orders 3.4.0" was released to "prod" and "cart 2.0.0" was released only to "int"
    And both have a current SBOM listing "pkg:npm/lodash@4.17.21"
    When I list the dependents of "pkg:npm/lodash@4.17.21" released to "prod"
    Then I see only "orders 3.4.0"

  @REQ-PKG-004
  Scenario: Tagging a package
    Given the tenant has the package "pkg:npm/lodash@4.17.21"
    When I set the tag "license-file" to "https://example.org/lodash/LICENSE" on it
    Then the response status is 200
    And searching packages with tag "license-file" finds "lodash 4.17.21"

  @REQ-PKG-004
  Scenario: A viewer cannot tag a package
    Given the tenant has the package "pkg:npm/lodash@4.17.21"
    And I am a "viewer" of tenant "acme"
    When I set the tag "license-file" to "x" on it
    Then the response status is 403

  @REQ-PKG-005 @ui
  Scenario: Which services contain a package
    Given "orders 3.4.0" and "cart 2.0.0" each have a current SBOM listing "pkg:npm/lodash@4.17.21"
    When I open the search page and search "lodash"
    And I open "lodash 4.17.21"
    Then the dependents table shows "orders 3.4.0" and "cart 2.0.0"
