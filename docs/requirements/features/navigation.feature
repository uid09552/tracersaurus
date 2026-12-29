# Status: Approved. Approver: uid09552, 2026-12-18. Requirements: ../navigation.md
Feature: App navigation

  @REQ-NAV-007 @ui
  Scenario: An unknown address says that the page was not found
    Given I am signed in
    When I open the address "/nope"
    Then I see "Page not found" with a link to the dashboard
    And the address is still "/nope"

  @REQ-NAV-008 @ui
  Scenario: The breadcrumb leads back to the filtered releases
    Given the Releases page filtered by "status=open"
    When I open the version "3.4.0" of "checkout" and then its service
    Then the breadcrumb leads through "Releases" to "checkout"
    And "Releases" opens the list with "status=open"

  @REQ-NAV-008 @ui
  Scenario: A page opened from a link
    When I open the address of the version "2.4.0" of "payments"
    Then the breadcrumb reads "Workspace", "Services", "payments", "2.4.0"
    And there is no back link

  @REQ-NAV-009 @ui
  Scenario: The stages look as on the Releases tab
    Given "payments 2.4.0" is released on "dev" and planned on "qa"
    Then its page and the versions of "payments" show "dev" as released and "qa" as planned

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

  @REQ-NAV-002 @ui
  Scenario: Jump to a menu entry with the keyboard
    Given the app shell is open
    When I press Ctrl+K, type "calen" and press Enter
    Then the browser navigates to "/calendar"
    And the search is closed

  @REQ-NAV-002 @ui
  Scenario: Find services, versions and release trains from any page
    Given project "Payments" has the service "payments-api" with version "2.10.0", the archived service "payments-old" and the release train "RT-2027-01"
    When I type "payments" into the global search
    Then the service "payments-api" and the version "payments-api 2.10.0" are offered with their project
    And "payments-old" is not offered
    When I select "payments-api 2.10.0"
    Then the page of that version opens
    When I type "rt-2027" into the global search and press Enter
    Then the page of the release train "RT-2027-01" opens

  @REQ-NAV-002 @ui
  Scenario: The tabs show one kind of result
    Given the global search shows results for "payments"
    When I select the tab "Versions"
    Then only versions are shown
    And each tab says how many results it has

  @REQ-NAV-002 @ui
  Scenario: Jump from one service to another
    Given the page of the service "payments-api" is open
    When I choose the service "ledger" in the global search
    Then the page shows "ledger"

  @REQ-NAV-002 @ui
  Scenario: Run a command
    Given I have the role "user"
    When I type "New service" into the global search and press Enter
    Then the form for a new service opens

  @REQ-NAV-002 @ui
  Scenario: A viewer gets no create commands
    Given I have the role "viewer"
    When I open the commands of the global search
    Then no command creates anything

  @REQ-NAV-002 @ui
  Scenario: The menu works when the data cannot be read
    Given the services cannot be read
    When I open the global search
    Then the menu entries and commands are offered
    And I can try again to read the data

  @REQ-NAV-003 @ui
  Scenario: The side navigation stays as I left it
    Given I open the application for the first time
    Then the side navigation is closed
    When I open it and reload
    Then it is open
    When I close it and reload
    Then it is closed

  @REQ-NAV-004 @ui
  Scenario: A moved box stays moved
    Given I look at a service
    When I move a box and reload
    Then the box is where I put it

  @REQ-NAV-005 @ui
  Scenario: The guided tour leads through the setup
    Given the project has nothing but its name
    When I open the guided tour
    Then it stands at the step for the stages
    When I choose a step
    Then its page is shown and what to use there is highlighted
    When I close the tour and reload
    Then it stays closed

  @REQ-NAV-006 @ui
  Scenario: Holding the name opens a game
    Given I am signed in
    When I hold the product name in the top navigation
    Then the game Release Snake opens
    When I close it and click the name
    Then I am on the dashboard

  @REQ-NAV-002 @ui
  Scenario: The shortcut leaves an open dialog alone
    Given a dialog is open
    When I press Ctrl+K
    Then the global search does not get the focus
