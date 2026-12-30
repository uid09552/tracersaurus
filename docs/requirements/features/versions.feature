# Status: Proposed. Approver: — (record name and date on approval). Requirements: ../versions.md
Feature: Service versions and release notes

  Background:
    Given I am a "user" of tenant "acme"
    And the project "shop" has stages "int", "prod" with "prod" as release-of-record
    And the project "shop" has service "orders" with the rule "prod" mandatory

  @REQ-VER-001
  Scenario: Look-alike version strings are different versions
    When I put the versions "1.2", "1.2.0" and "v1.2.0" of "orders"
    Then each response status is 201
    And "orders" has 3 versions

  @REQ-VER-002
  Scenario: Versions are sorted by the documented order
    Given "orders" has versions "1.10.0", "1.9.0", "main", "nightly", "1.10.0-rc.1"
    When I list the versions of "orders" sorted by "version"
    Then I see "1.9.0", "1.10.0-rc.1", "1.10.0", "main", "nightly" in that order
    When I list the versions of "orders" sorted by "-version"
    Then I see "1.10.0", "1.10.0-rc.1", "1.9.0", "nightly", "main" in that order

  @REQ-VER-003
  Scenario: The latest version counts pre-releases and ignores unparseable versions
    Given "orders" has versions "1.9.0", "2.0.0-rc.1", "nightly"
    When I get the service "orders"
    Then its latestVersion is "2.0.0-rc.1"

  @REQ-VER-004
  Scenario: Putting the same version twice updates it
    When I put version "3.4.0" of "orders" with release notes "First draft"
    Then the response status is 201
    When I put version "3.4.0" of "orders" with release notes "Final" and tag "commit=abc123"
    Then the response status is 200
    And "orders" has exactly one version "3.4.0" with release notes "Final" and tag "commit" "abc123"

  @REQ-VER-005
  Scenario Outline: Invalid version strings are rejected
    When I put version "<version>" of "orders"
    Then the response status is 422
    And "orders" has no versions

    Examples:
      | version              |
      | -1.0                 |
      | 1.0 beta             |
      | 1.0/2                |
      | a 129-character string |

  @REQ-VER-006
  Scenario: The release time comes from the release-of-record stage
    Given "orders 3.4.0" was released to "int" at "2027-01-10T08:00:00Z"
    And "orders 3.4.0" was released to "prod" at "2027-01-16T09:30:00Z"
    When I get the service version "orders 3.4.0"
    Then its releasedAt is "2027-01-16T09:30:00Z"
    And its stage "int" is "released" with requirement "optional"
    And its stage "prod" is "released" with requirement "mandatory"

  @REQ-VER-006
  Scenario: A version not yet released at the release-of-record stage has no release time
    Given "orders 3.5.0" was released to "int" at "2027-02-01T08:00:00Z"
    And "orders 3.5.0" is planned for "prod" on "2027-02-10"
    When I get the service version "orders 3.5.0"
    Then it has no releasedAt
    And its stage "prod" is "planned" with planned date "2027-02-10"

  @REQ-VER-007 @ui
  Scenario: Release notes are rendered sanitized
    Given "orders 3.4.0" has release notes "**Fixed** <script>window.pwned=1</script> [x](javascript:alert(1)) <img src=x onerror=alert(1)>"
    When I open the version detail of "orders 3.4.0"
    Then I see "Fixed" in bold
    And no script from the release notes ran
    And the page has no javascript: link and no onerror attribute

  # REQ-VER-009 to REQ-VER-011 scenarios approved by uid09552, 2026-12-26.
  @REQ-VER-009 @REQ-VER-010
  Scenario: One call registers a new service, its version and its release
    Given the project "shop" has no service "billing"
    When I register the release "1.0.0" of "billing" in "shop" at stage "prod"
    Then the response status is 201
    And "shop" has the service "billing"
    And the stage "prod" of "billing 1.0.0" is "released" today

  @REQ-VER-009
  Scenario: Only the version is registered without a stage
    When I register the release "1.0.0" of "orders" in "shop"
    Then the response status is 201
    And "orders 1.0.0" has no stage events

  @REQ-VER-010
  Scenario: A plan needs to be asked for
    When I register the release "1.0.0" of "orders" in "shop" at stage "prod" for tomorrow
    Then the response status is 422
    And "orders" has no versions
    When I register the plan "1.0.0" of "orders" in "shop" at stage "prod" for tomorrow
    Then the response status is 201
    And the stage "prod" of "orders 1.0.0" is "planned" for tomorrow

  @REQ-VER-011
  Scenario: Repeating the call changes nothing
    Given I registered the release "1.0.0" of "orders" in "shop" at stage "prod"
    When I register the release "1.0.0" of "orders" in "shop" at stage "prod"
    Then the response status is 200
    And "orders 1.0.0" has 1 stage event

  @REQ-VER-011
  Scenario: Another date for a released stage is refused
    Given I registered the release "1.0.0" of "orders" in "shop" at stage "prod"
    When I register the release "1.0.0" of "orders" in "shop" at stage "prod" for yesterday
    Then the response status is 409
    And "orders 1.0.0" has 1 stage event

  @REQ-VER-011
  Scenario: A plan sent again after the release changes nothing
    Given I registered the plan "1.0.0" of "orders" in "shop" at stage "prod" for tomorrow
    And I registered the release "1.0.0" of "orders" in "shop" at stage "prod"
    When I register the plan "1.0.0" of "orders" in "shop" at stage "prod" for tomorrow
    Then the response status is 200
    And the stage "prod" of "orders 1.0.0" is "released" today

  @REQ-VER-009
  Scenario: An archived service is not restored
    Given the service "orders" is archived
    When I register the release "1.0.0" of "orders" in "shop"
    Then the response status is 409

  @REQ-VER-012
  Scenario Outline: A new version must follow the service's rule
    Given the service "orders" has the version rule <rule>
    When I put version "<version>" of "orders"
    Then the response status is <status>

    Examples:
      | rule                  | version | status |
      | semver                | 1.2.3   | 201    |
      | semver                | v1.2.3  | 422    |
      | regex "2027\\.[0-9]+" | 2027.4  | 201    |
      | regex "2027\\.[0-9]+" | 2027.4a | 422    |
      | regex "\\d{4}\\.\\d+" | 2027.4  | 201    |

  @REQ-VER-012
  Scenario: Existing versions are not checked
    Given "orders" has versions "old-1"
    And the service "orders" has the version rule semver
    When I put version "old-1" of "orders" with release notes "still editable"
    Then the response status is 200

  @REQ-VER-012
  Scenario: A release call with a refused version stores nothing
    Given the service "orders" has the version rule semver
    When I register the release "v2" of "orders" in "shop" at stage "prod"
    Then the response status is 422
    And "orders" has no versions

  @REQ-VER-012
  Scenario: A release call for an existing version is not checked
    Given "orders" has versions "old-1"
    And the service "orders" has the version rule semver
    When I register the release "old-1" of "orders" in "shop" at stage "prod"
    Then the response status is 200

  @REQ-SVC-008
  Scenario: A rule can be removed
    Given the service "orders" has the version rule semver
    When I remove the version rule of "orders"
    And I put version "v1" of "orders"
    Then the response status is 201

  @REQ-SVC-008
  Scenario: A broken pattern is refused
    When I set the version rule of "orders" to regex "("
    Then the response status is 422

  @REQ-VER-009
  Scenario: An unknown stage stores nothing and names the valid ones
    When I register the release "1.0.0" of "billing" in "shop" at stage "nope"
    Then the response status is 422
    And the problem names the stages "int" and "prod"
    And "shop" has no service "billing"

  @REQ-VER-015 @ui
  Scenario: Each stage is a column
    Given "payments 2.4.0" is released on "dev" and planned on "qa"
    When I look at the versions of "payments"
    Then the row of "2.4.0" shows "dev" as published and "qa" as planned with its date

  @REQ-VER-016 @ui
  Scenario: The next release starts from the table
    Given "payments 2.4.0" is released on "dev" only
    When I choose "Release to qa" for "2.4.0" and save
    Then "2.4.0" is released on "qa"

  @REQ-VER-016 @ui
  Scenario: A viewer gets no release action
    Given I am a "viewer"
    When I look at the versions of "payments"
    Then no release action is offered

  @REQ-VER-017 @ui
  Scenario: A version opens in place
    When I open the row of "2.4.0"
    Then its release notes, components, SBOMs and users are shown without leaving the page
