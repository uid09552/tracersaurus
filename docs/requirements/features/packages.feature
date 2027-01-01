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

  @REQ-PKG-006 @ui
  Scenario: Explore is limited to a time range
    Given today is "2026-12-17"
    When I open the search page and choose the tab "Explore"
    Then I see the releases from "2026-09-17" to "2026-12-17"
    When I choose "12 months"
    Then I see the releases from "2025-12-17" to "2026-12-17"
    And the URL records the tab and the time range

  @REQ-PKG-007 @ui
  Scenario: Explore drills down from a release to sub-components
    Given the release train "RT-2026.12" contains "payments 2.4.0", released to "dev"
    And "payments 2.4.0" depends on "auth 1.3.0" and on the package "express 4.19.0"
    And "express 4.19.0" depends on the package "qs 6.0.0" in that version
    When I open the Explore tab
    Then the graph shows "RT-2026.12", "payments 2.4.0", "dev" and "auth 1.3.0"
    And the graph does not show "express 4.19.0"
    When I open the components of "payments 2.4.0"
    Then the graph shows "express 4.19.0"
    When I open the sub-components of "express 4.19.0"
    Then the graph shows "qs 6.0.0"

  @REQ-PKG-008 @ui
  Scenario: A selected release grays out the other paths
    Given the release train "RT-2026.12" contains "payments 2.4.0"
    And the release train "RT-2026.11" contains "orders 9.0.0"
    When I select "RT-2026.12" in Explore
    Then "RT-2026.11" and "orders 9.0.0" are grayed out
    And "RT-2026.12" and "payments 2.4.0" are not
    When I close the details
    Then nothing is grayed out

  @REQ-PKG-008 @ui
  Scenario: A selected stage grays out what is not in that stage
    Given "payments 2.4.0" in "RT-2026.12" is planned for "qa"
    And "orders 9.0.0" in "RT-2026.11" is only released to "dev"
    When I select the stage "qa" in Explore
    Then "RT-2026.11", "orders 9.0.0" and "dev" are grayed out
    And "qa", "payments 2.4.0" and "RT-2026.12" are not

  @REQ-PKG-009 @ui
  Scenario: Details with dates are shown to the left of the graph
    Given the release train "RT-2026.12" runs from "2026-12-01" to "2026-12-19" with the milestone "code freeze" planned for "2026-12-10"
    And "payments 2.4.0" in it was released to "dev" on "2026-12-05" and is planned for "qa" on "2026-12-12"
    When I select "RT-2026.12" in Explore
    Then left of the graph I see "01-12-2026", "19-12-2026" and "code freeze"
    When I select "payments 2.4.0"
    Then left of the graph I see "Released 05-12-2026" for "dev" and "Planned 12-12-2026" for "qa"

  @REQ-PKG-011
  Scenario Outline: What contained a package on a past date
    Given "orders 2.4.0" contains "log4j 2.14.1"
    And "orders 2.4.0" was released to "prod" at "2027-01-02T10:00:00Z"
    And "orders 2.4.0" was rolled back from "prod" at "2027-01-16T11:00:00Z"
    And "orders 2.4.0" is archived today
    When I list the dependents of "log4j 2.14.1" in "prod" as of "<time>"
    Then "orders 2.4.0" is <listed>

    Examples:
      | time                 | listed     |
      | 2027-01-01T00:00:00Z | not listed |
      | 2027-01-02T10:00:00Z | listed     |
      | 2027-01-16T11:00:00Z | not listed |

  @REQ-PKG-011
  Scenario Outline: Refused requests for a past date
    When I list the dependents of "log4j 2.14.1" with <request>
    Then the response status is <status>

    Examples:
      | request                        | status |
      | an asOf and no stageId         | 422    |
      | asOf "yesterday"               | 400    |
      | a cursor made without the asOf | 400    |

  @REQ-PKG-011
  Scenario: Another tenant's package is not found
    Given I am a "viewer" of tenant "globex"
    When I list the dependents of the "acme" package "log4j 2.14.1" in "prod" as of "2027-01-03T00:00:00Z"
    Then the response status is 404

  @REQ-PKG-012 @ui
  Scenario: A past date on the package page
    Given I opened the package "log4j 2.14.1" and filtered by stage "prod"
    When I pick the date "2027-01-03"
    Then the URL has "asOf=2027-01-03"
    And the page says that it shows prod at the end of 2027-01-03 with today's dependencies
