# Status: Proposed. Approver: — (record name and date on approval). Requirements: ../audit.md
Feature: Change history and audit log

  @REQ-AUD-001 @REQ-AUD-002
  Scenario: An overwritten version and a moved date show old and new
    Given a version "1.0.0" with release notes and a planned date
    When someone overwrites the notes and moves the date with a reason
    Then both changes show the old value, the new value, who and when

  @REQ-AUD-003 @ui
  Scenario: Searching the audit log
    Given changes exist
    When I open "Audit log" from the menu and search for a word
    Then only the matching changes are listed, newest first

  @REQ-AUD-004 @ui
  Scenario: History on the service and version pages
    When I open a service or a version
    Then I see the changes of that record

  @REQ-AUD-005
  Scenario: The history is read-only and per tenant
    Given changes of the tenant "acme"
    Then nobody can edit or delete them
    And the tenant "globex" sees none of them

  @REQ-AUD-006
  Scenario: A project deleted for good
    Given a project with history
    When it is deleted for good
    Then only the record of the deletion is left

  @REQ-AUD-007
  Scenario: Keys and users are not recorded
    When an API key is created
    Then no entry appears in the history

  # REQ-AUD-008 scenarios approved by uid09552, 2026-12-25.
  @REQ-AUD-008
  Scenario: Old history is removed after the retention period
    Given the retention period is 90 days
    And changes 91 and 89 days old in the tenants "acme" and "globex"
    When the worker removes old history
    Then only the changes 89 days old are left

  @REQ-AUD-008
  Scenario: Without a retention period everything is kept
    Given no retention period is set
    And a change 3650 days old
    When the worker runs
    Then the change is still there

  @REQ-AUD-008
  Scenario: A period under 30 days is refused
    Given the retention period is set to 29 days
    Then the service does not start
