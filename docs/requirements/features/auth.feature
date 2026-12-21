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

  @REQ-AUTH-007
  Scenario Outline: The token lifetime is bounded
    Given a valid token in tenant "acme" with role "user" that <lifetime>
    When the caller requests GET /projects
    Then the response status is <status>

    Examples:
      | lifetime                             | status |
      | has no exp                           | 401    |
      | lives 2 hours with a limit of 1 hour | 401    |
      | lives 1 hour with a limit of 1 hour  | 200    |
      | expired 30 seconds ago               | 200    |
      | expired 2 minutes ago                | 401    |
      | becomes valid in 30 seconds          | 200    |
      | becomes valid in 2 minutes           | 401    |

  @REQ-AUTH-008
  Scenario: An unknown key id triggers one refresh of the key set
    Given the identity provider rotates its signing key
    When the caller sends 5 requests with a token signed by the new key within a minute
    Then the key set is fetched at most once
    And the requests succeed once the new key is known

  @REQ-AUTH-008
  Scenario: Cached keys survive a short outage
    Given the key set was fetched 30 minutes ago and the endpoint is down
    When the caller requests GET /projects with a valid token signed by a cached key
    Then the response status is 200

  @REQ-AUTH-008
  Scenario: The service fails closed after a long outage
    Given the key set was fetched 2 hours ago and the endpoint is down
    When the caller requests GET /projects with a valid token signed by a cached key
    Then the response status is 503

  @REQ-AUTH-008
  Scenario: The key set is only fetched over HTTPS
    Given the issuer is configured with an http:// key set address that is not loopback
    When the server starts
    Then the process exits with a non-zero status and a message naming the HTTPS rule

  @REQ-AUTH-009
  Scenario: Claims can be read from nested paths
    Given the claim names are "realm_access.tenant" and "realm_access.roles"
    And a valid token with {"realm_access": {"tenant": "acme", "roles": ["viewer"]}}
    When the caller requests GET /me
    Then the response has tenant "acme" and role "viewer"

  @REQ-AUTH-009
  Scenario Outline: The tenant claim must be a single string
    Given a valid token with role "user" and tenant claim <value>
    When the caller requests GET /projects
    Then the response status is 403

    Examples:
      | value              |
      | ["acme"]           |
      | 42                 |
      | {"name": "acme"}   |
      | ""                 |

  @REQ-AUTH-009
  Scenario Outline: The role claim may be a string or an array, unknown values are ignored
    Given a valid token in tenant "acme" with role claim <value>
    When the caller requests GET /me
    Then the response has role "<role>"

    Examples:
      | value                    | role   |
      | "viewer"                 | viewer |
      | ["viewer"]               | viewer |
      | ["admin", "viewer"]      | viewer |
      | ["viewer", "user"]       | user   |

  @REQ-AUTH-010
  Scenario: Concurrent first requests create one user
    Given no user "alice" exists in tenant "acme"
    When 20 requests with a valid token for subject "alice" in tenant "acme" arrive at the same time
    Then tenant "acme" has exactly one user with subject "alice"

  @REQ-AUTH-010
  Scenario: The same subject of another issuer is another user
    Given a user "alice" of issuer "https://idp-a.example" exists in tenant "acme"
    When a token for subject "alice" of issuer "https://idp-b.example" is used in tenant "acme"
    Then tenant "acme" has two users with subject "alice"

  @REQ-AUTH-010
  Scenario: Display name and role follow the latest token
    Given user "alice" has displayName "Alice" and role "user" in tenant "acme"
    When a valid token for subject "alice" named "Alice B." with role "viewer" is used in tenant "acme"
    Then user "alice" has displayName "Alice B." and role "viewer"
    And the time the role was seen is the time of that request

  @REQ-AUTH-010
  Scenario: A token without a name falls back to the subject
    Given a valid token for subject "alice" without a name in tenant "acme" with role "user"
    When the caller requests GET /me
    Then the response has displayName "alice"

  @REQ-AUTH-011
  Scenario: A database failure never grants access
    Given the database is unavailable
    When the caller requests GET /projects with a valid token
    Then the response status is 503
    And no data is returned


  # ---- Browser login at the gateway (approved 2026-12-21, ADR 0020).
  # Checked by deploy/apisix/test/run.sh against a stub identity provider and by
  # the frontend specs; the backend scenarios above are unchanged.

  @REQ-AUTH-020 @REQ-AUTH-021
  Scenario: A browser signs in through the gateway
    Given a browser without a session
    When it opens "/"
    Then it is redirected to the identity provider with response_type "code", the gateway's client id, a nonce and an S256 code challenge
    When the user signs in at the identity provider
    Then the gateway exchanges the code with its client secret and the PKCE verifier
    And the browser is redirected back to "/"
    And it holds a session cookie that is HttpOnly, Secure and SameSite=Lax
    And no response to the browser contains a token

  @REQ-AUTH-022
  Scenario: The session's token reaches the backend, the cookie does not
    Given a browser with a session
    When the page requests GET /api/v1/me
    Then the backend receives "Authorization: Bearer" with the session's access token
    And the backend receives no Cookie header

  @REQ-AUTH-022 @REQ-AUTH-028
  Scenario: The access token is renewed
    Given a browser with a session whose access token expires within 30 seconds
    When the page sends 10 requests to GET /api/v1/me at the same time
    Then every response status is 200
    And the backend receives a new access token

  @REQ-AUTH-023
  Scenario Outline: A write needs the CSRF header and the UI's origin
    Given a browser with a session
    When the page sends POST /api/v1/projects <with>
    Then the response status is <status>

    Examples:
      | with                                                      | status |
      | with "X-Tracersaurus-CSRF: 1"                             | 200    |
      | without "X-Tracersaurus-CSRF"                             | 403    |
      | with "X-Tracersaurus-CSRF: 1" and Origin of another site  | 403    |

  @REQ-AUTH-023
  Scenario: The UI sends the CSRF header
    When the UI calls the API
    Then every request carries "X-Tracersaurus-CSRF: 1" and no Authorization header

  @REQ-AUTH-024
  Scenario: Without a session
    Given a browser without a session
    When the page requests GET /api/v1/me
    Then the response status is 401
    When it opens "/projects"
    Then it is redirected to the identity provider

  @REQ-AUTH-024
  Scenario: The UI recovers from an ended session once
    Given the UI got 401 from the API
    Then it reloads the page
    When it gets 401 again within a minute
    Then it shows the error state instead of reloading

  @REQ-AUTH-025
  Scenario: Sign out
    Given a browser with a session
    When it opens "/logout"
    Then the session cookie is cleared
    And it is redirected to the identity provider's end-session endpoint and then to "/signed-out"
    And "/signed-out" is served without a session
    And GET /api/v1/me answers 401

  @REQ-AUTH-026
  Scenario Outline: Own credentials are never a session
    Given a browser with a session
    When a request to GET /api/v1/me carries the cookie and <credential>
    Then the backend receives <credential> and not the session's token

    Examples:
      | credential                  |
      | its own bearer token        |
      | an X-API-Key header         |

  @REQ-AUTH-027
  Scenario: A session works on another replica
    Given a session made on gateway replica A
    When the browser requests GET /api/v1/me at replica B with the same session secret
    Then the response status is 200
