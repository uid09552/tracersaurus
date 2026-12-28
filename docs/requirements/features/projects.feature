# Status: Approved. Approver: uid09552, 2026-12-13. Requirements: ../projects.md
Feature: Projects, labels and search

  Background:
    Given the tenants "acme" and "globex" exist
    And I am a "user" of tenant "acme"

  @REQ-PROJ-001
  Scenario: A project gets the default stages
    When I create a project "shop" with labels "payments" and "web"
    Then the response status is 201
    And the project "shop" has stages "dev", "qa", "prod" in that order
    And "prod" is the release-of-record stage

  @REQ-PROJ-009
  Scenario: An archived project is deleted for good
    Given the archived project "shop" with releases and release trains
    When I delete "shop" with its current ETag
    Then the response status is 204
    And "shop", its services, versions, stage events and release trains are gone
    And other projects are unchanged

  @REQ-PROJ-009
  Scenario: A project that is in use is not deleted
    Given a project that is not archived, or that another project depends on
    When I delete it
    Then the response status is 409
    And nothing is removed

  @REQ-PROJ-010 @ui
  Scenario: Archived projects are shown, restored or deleted
    Given the archived project "shop"
    When I switch on "Show archived"
    Then I see "shop" with the actions "Restore" and "Delete permanently"
    And "Delete permanently" works only after I typed "shop"

  @REQ-PROJ-002
  Scenario: A project gets the stages given at creation
    When I create a project "billing" with stages "int", "alpha", "live"
    Then the project "billing" has stages "int", "alpha", "live" in that order
    And "live" is the release-of-record stage

  @REQ-PROJ-003
  Scenario: Project names are unique per tenant
    Given the project "shop" exists in tenant "acme"
    When I create a project "shop"
    Then the response status is 409

  @REQ-PROJ-003
  Scenario: The same name is allowed in another tenant
    Given the project "shop" exists in tenant "acme"
    When a "user" of tenant "globex" creates a project "shop"
    Then the response status is 201

  @REQ-PROJ-004
  Scenario Outline: Invalid project input is rejected
    When I create a project "shop" with <input>
    Then the response status is 422
    And the problem lists the field "<field>" in errors

    Examples:
      | input                         | field  |
      | the label "Payments!"         | labels |
      | 21 labels                     | labels |
      | 21 stages                     | stages |
      | stages "qa" and "qa"          | stages |
      | an unknown field "owner"      | owner  |

  @REQ-PROJ-005
  Scenario: An archived project keeps its data and leaves the list
    Given the project "legacy" exists with service "old-api" version "1.0.0"
    When I archive the project "legacy"
    Then the response status is 200
    And listing projects does not show "legacy"
    And getting the project "legacy" by its ID shows it as archived
    And the service version "old-api 1.0.0" can still be read

  @REQ-PROJ-011
  Scenario: An archived project is read-only
    Given the archived project "legacy" with a service, a version, a stage and a release train
    When I try any change below "legacy"
    Then each response status is 409
    And nothing in "legacy" has changed
    When I restore "legacy"
    Then the same changes are accepted again

  @REQ-PROJ-005
  Scenario: A viewer cannot change a project
    Given the project "shop" exists
    And I am a "viewer" of tenant "acme"
    When I rename the project "shop" to "store"
    Then the response status is 403
    And the project is still named "shop"

  @REQ-PROJ-006
  Scenario Outline: Projects are found by name and label
    Given the projects "shop" with label "web", "shop-admin" with labels "web" and "internal", and "billing" with label "payments"
    When I list projects with <query>
    Then I see the projects <result> in that order

    Examples:
      | query                            | result                  |
      | q "SHOP"                         | "shop", "shop-admin"    |
      | name "shop"                      | "shop"                  |
      | label "web"                      | "shop", "shop-admin"    |
      | labels "web" and "internal"      | "shop-admin"            |
      | q "bill" and label "web"         | none                    |

  @REQ-PROJ-006
  Scenario: Project lists are paged
    Given 60 projects exist
    When I list projects with limit 50
    Then I see 50 projects and a nextCursor
    When I list projects with that cursor
    Then I see the remaining 10 projects and no nextCursor

  @REQ-PROJ-007 @ui
  Scenario: Searching and filtering projects in the UI
    Given the projects "shop" with label "web" and "billing" with label "payments"
    When I open the project list and type "sho" in the search field
    Then the list shows "shop" only
    When I clear the search and select the label chip "payments"
    Then the list shows "billing" only

  @REQ-PROJ-007 @ui
  Scenario: A viewer sees no write controls
    Given I am a "viewer" of tenant "acme"
    When I open the project list
    Then there is no "New project" button and no edit action

  @REQ-PROJ-008 @ui
  Scenario: Open a project dashboard
    Given the project list shows the project "shop"
    When I activate the Open action for "shop"
    Then the dashboard opens with "shop" selected

  @REQ-PROJ-008 @ui
  Scenario: Open a project by double-clicking its row
    Given the project list shows the project "shop"
    When I double-click a non-interactive area of the "shop" row
    Then the dashboard opens with "shop" selected

  @REQ-PROJ-008 @ui
  Scenario: Row actions stay independent
    Given I am a user and the project list shows "shop"
    When I activate Edit for "shop"
    Then the edit project dialog opens without navigating to the dashboard

  @REQ-PROJ-008 @ui
  Scenario: Keyboard and viewer access
    Given I am a viewer and the project list shows "shop"
    When I focus and activate Open for "shop" using the keyboard
    Then the dashboard opens with "shop" selected
    And no Edit action is offered
