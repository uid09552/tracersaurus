# Status: Approved. Approver: uid09552, 2026-12-18. Requirements: ../navigation.md
Feature: App navigation

  @REQ-NAV-001 @ui
  Scenario: Navigate to a workspace view from its category
    Given the app shell is open
    When I expand "Workspace" and select "Services"
    Then the browser navigates to "/services"
    And "Services" and "Workspace" are shown as active

  @REQ-NAV-001 @ui
  Scenario: A project route keeps its navigation context
    Given I open a project-specific route
    Then "Projects" and "Workspace" are shown as active

  @REQ-NAV-001 @ui
  Scenario: Release pages share one navigation category
    Given the app shell is open
    When I expand "Release Management" and select "Calendar"
    Then the browser navigates to "/calendar"
    And "Calendar" and "Release Management" are shown as active

  @REQ-NAV-001 @ui
  Scenario: A collapsed category supports keyboard navigation
    Given the sidebar is collapsed
    When I focus "Workspace" and press Enter
    Then focus moves to its first child, "Projects"
    When I press Escape
    Then the category closes and focus returns to "Workspace"
