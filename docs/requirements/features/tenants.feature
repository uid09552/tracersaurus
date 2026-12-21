# Status: Proposed. Approver: — (record name and date on approval). Requirements: ../tenants.md
Feature: Tenant isolation and provisioning
  Each tenant sees only its own data.

  Background:
    Given the tenants "acme" and "globex" exist
    And "acme" has a project "shop" with service "orders" version "3.4.0"
    And "globex" has a project "shop" with service "orders" version "3.4.0"

  @REQ-TEN-001
  Scenario: Lists show only the caller's tenant
    Given I am a "user" of tenant "acme"
    When I list projects
    Then I see exactly one project "shop"
    And its ID is the ID of the "acme" project

  @REQ-TEN-001
  Scenario: Another tenant's ID is not found
    Given I am a "user" of tenant "globex"
    When I request the "acme" service version "orders 3.4.0" by its ID
    Then the response status is 404
    And the problem body is the same as for an ID that does not exist

  @REQ-TEN-001
  Scenario Outline: Another tenant's ID in a request body is not found
    Given I am a "user" of tenant "globex"
    When I <write> that names an ID from tenant "acme"
    Then the response status is 404
    And nothing was changed in either tenant

    Examples:
      | write                                                  |
      | record a stage event that supersedes an event          |
      | add a dependency on a service version                  |
      | set a stage rule for a stage                           |

  @REQ-TEN-002
  Scenario Outline: A tenant named by the client is ignored
    Given I am a "user" of tenant "globex"
    When I list projects with <tenant hint> naming "acme"
    Then I see only projects of tenant "globex"

    Examples:
      | tenant hint                |
      | a query parameter tenant   |
      | a header X-Tenant          |

  @REQ-TEN-003
  Scenario: The same SBOM in two tenants stays separate
    Given "acme" and "globex" each upload the same CycloneDX file to "orders 3.4.0"
    And both uploads are parsed
    When I am a "user" of tenant "acme" and search packages for "lodash"
    Then every package ID I see belongs to tenant "acme"
    And the package's dependents list only "acme" service versions

  @REQ-TEN-004
  Scenario: An operator creates a tenant
    Given no tenant "initech" exists
    When an operator runs "tracersaurus tenant create initech"
    Then the command exits with status 0 and prints the new tenant's ID
    And a valid token for tenant "initech" with role "viewer" gets 200 on GET /me

  @REQ-TEN-004 @REQ-AUTH-003
  Scenario: A provisioned organization ID authenticates
    Given no tenant "org_AbC123" exists
    When an operator creates tenant "org_AbC123"
    Then the command succeeds
    And a valid token with tenant "org_AbC123" and role "user" gets 200 on GET /me
    And the response tenant name is "org_AbC123"

  @REQ-TEN-001 @REQ-AUTH-003
  Scenario: Case-sensitive names select separate tenants
    Given tenants "Acme" and "acme" exist and each has a different project
    When a caller with a valid token for "Acme" lists projects
    Then only the "Acme" tenant's project is returned
    And requesting the "acme" tenant's project by ID returns 404

  @REQ-AUTH-003
  Scenario: A differently cased unknown tenant is forbidden
    Given tenant "org_AbC123" exists and tenant "org_abc123" does not
    When a valid token for tenant "org_abc123" requests GET /me
    Then the response status is 403

  @REQ-TEN-004
  Scenario: Creating an existing tenant fails
    When an operator runs "tracersaurus tenant create acme"
    Then the command exits with status 1 and reports that the tenant already exists
    And tenant "acme" is unchanged

  @REQ-TEN-005
  Scenario Outline: Invalid and reserved tenant names are rejected
    When an operator runs "tracersaurus tenant create <name>" outside dev mode
    Then the command exits with status 1 and names the rule that was broken
    And no tenant "<name>" exists

    Examples:
      | name      |
      | demo      |
      | admin     |
      | Demo      |
      | dEmO      |
      | ADMIN     |
      | System    |
      | DEFAULT   |
      | Public    |
      | a         |
      | -acme     |
      | acme-     |
      | _acme     |
      | acme_     |
      | acme.1    |
