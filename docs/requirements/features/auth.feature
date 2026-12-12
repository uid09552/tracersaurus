# Status: Proposed. Approver: — (record name and date on approval). Requirements: ../auth.md
Feature: Authentication and roles
  People log in through OIDC. The token carries the tenant and the role.

  Background:
    Given the tenant "acme" exists
    And the identity provider issues tokens for audience "tracersaurus"

  @REQ-AUTH-001
  Scenario: A valid token authenticates the caller
    Given a valid token for subject "alice" named "Alice" in tenant "acme" with role "user"
    When the caller requests GET /me
    Then the response status is 200
    And the response has subject "alice", displayName "Alice", tenant "acme", role "user" and authMethod "jwt"

  @REQ-AUTH-002
  Scenario Outline: An invalid token is rejected
    Given a token for tenant "acme" with role "user" that is <defect>
    When the caller requests GET /projects
    Then the response status is 401
    And the response is a problem with a traceId

    Examples:
      | defect                         |
      | expired                        |
      | issued for another audience    |
      | issued by another issuer       |
      | signed with an unknown kid     |
      | using alg none                 |
      | signed with HS256              |
      | carrying an invalid signature  |

  @REQ-AUTH-002
  Scenario: A request without credentials is rejected
    When an anonymous caller requests GET /projects
    Then the response status is 401

  @REQ-AUTH-003
  Scenario Outline: A token without a known tenant is forbidden
    Given a valid token with role "user" and <tenant claim>
    When the caller requests GET /projects
    Then the response status is 403

    Examples:
      | tenant claim              |
      | no tenant claim           |
      | tenant claim "unknown-co" |

  @REQ-AUTH-004
  Scenario Outline: A token without a known role is forbidden
    Given a valid token in tenant "acme" with <role claim>
    When the caller requests GET /projects
    Then the response status is 403

    Examples:
      | role claim             |
      | no role claim          |
      | role claim "admin"     |
      | an empty role list     |

  @REQ-AUTH-004
  Scenario: The higher of two roles wins
    Given a valid token in tenant "acme" with roles "viewer" and "user"
    When the caller requests GET /me
    Then the response has role "user"

  @REQ-AUTH-005
  Scenario: A viewer cannot write
    Given a valid token for subject "victor" in tenant "acme" with role "viewer"
    When the caller calls every operation whose x-roles is [user]
    Then every response status is 403
    And nothing was changed in tenant "acme"

  @REQ-AUTH-005
  Scenario: A viewer can read
    Given a valid token for subject "victor" in tenant "acme" with role "viewer"
    When the caller calls every operation whose x-roles includes viewer
    Then no response status is 401 or 403

  @REQ-AUTH-006
  Scenario: A user record is created at first login
    Given no user "alice" exists in tenant "acme"
    And a valid token for subject "alice" named "Alice" in tenant "acme" with role "user"
    When the caller requests GET /me twice
    Then tenant "acme" has exactly one user with subject "alice" and displayName "Alice"
