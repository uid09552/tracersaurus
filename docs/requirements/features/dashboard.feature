# Status: Approved in the session. Approver: max rgbg, in the session ("Approve the scenarios and build it"; REQ-DSH-009 to 012: "Approve the tree scenarios and build it"). Requirements: ../dashboard.md
Feature: Main dashboard: release train status by stage

  Background:
    Given I am a "user" of tenant "acme"
    And today is "2026-12-14" (UTC)
    And the project "shop" has stages "dev", "qa", "prod" with "prod" as release-of-record
    And the project "shop" has services "orders" and "cart"
    And the release train "RTrain-2026.12" in "shop" runs from "2026-12-01" to "2027-01-31"

  @REQ-DSH-001
  Scenario: The dashboard shows each service version in its stage bar
    Given "orders 2.16.0" was released to "dev" at "2026-12-02T09:00:00Z" and to "qa" at "2026-12-09T09:00:00Z"
    And "cart 1.2.0" has a planned date "2026-12-28" at "prod"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the row "orders" shows version "2.16.0"
    And the "dev" and "qa" bars of "orders" are shown as actual dates
    And the "prod" bar of "cart" is shown as a planned date "2026-12-28"

  @REQ-DSH-002
  Scenario: Unselected stages are hidden from the timeline
    When I open the dashboard for "RTrain-2026.12" in "shop" with only stage "prod" selected
    Then the timeline shows the "prod" columns only
    And the URL contains "stages=prod"

  @REQ-DSH-003
  Scenario: Planned and actual dates are shown separately, with the stage named
    Given "orders 2.16.0" has a planned date "2026-12-20" at "qa" and an actual date "2026-12-22" at "qa"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the "qa" entry of "orders" shows "planned 2026-12-20" and "actual 2026-12-22"
    And no date is shown without its stage name

  @REQ-DSH-004
  Scenario: Selecting a row opens its component details
    Given "orders 2.16.0" is in "RTrain-2026.12"
    When I select the row "orders" on the dashboard
    Then the details panel shows "orders" version "2.16.0"
    And the URL contains the selected version

  @REQ-DSH-005
  Scenario: A viewer sees no create control
    Given I am a "viewer" of tenant "acme"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then there is no "New release" control on the page

  @REQ-DSH-006
  Scenario: A release train with no services shows an empty state
    Given the release train "RTrain-2027.01" in "shop" has no members
    When I open the dashboard for "RTrain-2027.01" in "shop"
    Then the page shows the empty state "No services in this release train yet"

  @REQ-DSH-007
  Scenario: A failed load shows the trace ID
    Given the schedule endpoint fails with status 500 and traceId "abc123"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the page shows the error state with traceId "abc123"

  @REQ-DSH-008
  Scenario: Another tenant's train is not shown
    Given the release train "RTrain-2026.12" belongs to tenant "other"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the response status is 404
    And the page shows no release train data

  @REQ-DSH-009
  Scenario: The details panel shows the direct dependencies of the selected version as a tree
    Given "orders 2.16.0" depends on "payments 3.8.1" and on the package "pkg:npm/lodash@4.17.21"
    When I select the row "orders" on the dashboard
    Then the dependency tree below the table has the root "orders 2.16.0"
    And the root has the children "payments 3.8.1" and "lodash 4.17.21"
    And each child shows its origin "manual" or "sbom"

  @REQ-DSH-010
  Scenario: A node expands one level at a time
    Given "payments 3.8.1" depends on "iam 1.0.0"
    And I selected the row "orders" on the dashboard
    When I expand "payments 3.8.1" in the dependency tree
    Then "iam 1.0.0" is shown below "payments 3.8.1"
    And a node without dependencies has no expand control

  @REQ-DSH-011
  Scenario: A cycle ends the tree
    Given "payments 3.8.1" depends on "orders 2.16.0"
    And I selected the row "orders" on the dashboard
    When I expand "payments 3.8.1" in the dependency tree
    Then "orders 2.16.0" is shown marked "already shown" and has no expand control

  @REQ-DSH-012
  Scenario: No selection, no dependencies and failures have their own states
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the dependency tree area says "Select a service to see its dependencies"
    When I select a row whose version has no dependencies
    Then the dependency tree area shows the empty state "No dependencies"
    When loading the dependencies fails with status 500 and traceId "abc123"
    Then the dependency tree area shows the error state with traceId "abc123"

