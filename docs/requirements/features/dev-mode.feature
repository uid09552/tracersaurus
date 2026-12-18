# Status: Proposed. Approver: — (record name and date on approval). Requirements: ../dev-mode.md
Feature: Dev mode
  Authorization off for local work, with safeguards.

  @REQ-DEV-001
  Scenario: Every request runs as dev in tenant demo
    Given the server runs "serve --dev-mode --bind 127.0.0.1:8080"
    When an anonymous caller requests GET /me
    Then the response status is 200
    And the response has subject "dev", tenant "demo" and role "user"
    And the tenant "demo" exists

  @REQ-DEV-001
  Scenario: Dev data is isolated like any tenant
    Given the tenant "acme" has a project "shop"
    And the server runs "serve --dev-mode --bind 127.0.0.1:8080"
    When an anonymous caller lists projects
    Then "shop" is not in the list

  @REQ-DEV-002
  Scenario Outline: Dev mode refuses a non-loopback address
    When I start "serve --dev-mode --bind <address>"
    Then the process exits with a non-zero status and a message naming the loopback rule

    Examples:
      | address        |
      | 0.0.0.0:8080   |
      | [::]:8080      |
      | 10.0.0.5:8080  |

  @REQ-DEV-002
  Scenario Outline: Dev mode starts on loopback
    When I start "serve --dev-mode --bind <address>"
    Then the server answers GET /healthz with 200

    Examples:
      | address          |
      | 127.0.0.1:8080   |
      | [::1]:8080       |

  @REQ-DEV-003
  Scenario: Dev mode refuses a configured identity provider
    Given an OIDC issuer is configured
    When I start "serve --dev-mode --bind 127.0.0.1:8080"
    Then the process exits with a non-zero status and a message naming the issuer rule

  @REQ-DEV-004
  Scenario: Dev mode warns repeatedly
    When the server runs "serve --dev-mode --bind 127.0.0.1:8080" for longer than the warning interval
    Then the log contains "DEV MODE: authorization is disabled" at startup and again after the interval

  @REQ-DEV-005
  Scenario: Responses are marked
    Given the server runs "serve --dev-mode --bind 127.0.0.1:8080"
    When an anonymous caller requests GET /me
    Then the response has the header "X-Tracersaurus-Dev-Mode: true"
    And the response has devMode true and authMethod "dev"

  @REQ-DEV-006 @ui
  Scenario: The UI shows a banner
    Given the server runs in dev mode
    When I open any page of the UI
    Then a banner says that dev mode is on and authorization is disabled

  @REQ-DEV-007
  Scenario Outline: Only the flag enables dev mode
    Given <setting>
    When I start "serve --bind 127.0.0.1:8080"
    Then an anonymous GET /projects gets 401

    Examples:
      | setting                                                |
      | the environment variable TRACERSAURUS_DEV_MODE is "true" |
      | the config file sets dev_mode to true                  |

  @REQ-DEV-008
  Scenario: The demo tenant is unreachable outside dev mode
    Given the tenant "demo" exists from an earlier dev run
    And the server runs without dev mode
    When a caller with a valid token for tenant "demo" requests GET /projects
    Then the response status is 403

  @REQ-DEV-009
  Scenario: Images and charts never enable dev mode
    When the backend image's entry point and every rendered Helm template are inspected
    Then none contains "--dev-mode"

  @REQ-DEV-009
  Scenario: Only the local development compose file may pass dev mode
    When every Dockerfile, compose file, chart, manifest and workflow is inspected
    Then "--dev-mode" appears only in "deploy/compose/compose.dev.yaml"

  @REQ-DEV-010
  Scenario: A normal start requires authentication
    Given the server runs "serve --bind 127.0.0.1:8080" with an OIDC issuer configured
    When an anonymous caller requests GET /projects
    Then the response status is 401

  @REQ-DEV-011
  Scenario Outline: Dev mode serves only loopback host names
    Given the server runs "serve --dev-mode --bind 127.0.0.1:8080"
    When a caller requests GET /healthz with Host "<host>"
    Then the response status is <status>

    Examples:
      | host                  | status |
      | localhost:8080        | 200    |
      | 127.0.0.1:8080        | 200    |
      | [::1]:8080            | 200    |
      | evil.example.com      | 403    |
      | localhost.evil.com    | 403    |

  @REQ-DEV-011
  Scenario Outline: Dev mode refuses foreign origins
    Given the server runs "serve --dev-mode --bind 127.0.0.1:8080"
    When a caller requests GET /me with Origin "<origin>"
    Then the response status is <status>

    Examples:
      | origin                    | status |
      | http://localhost:4200     | 200    |
      | https://evil.example.com  | 403    |

  @REQ-DEV-011
  Scenario: Dev mode refuses a metrics address that is not loopback
    When I start "serve --dev-mode --bind 127.0.0.1:8080" with metrics_bind "0.0.0.0:9090"
    Then the process exits with a non-zero status and a message naming the loopback rule

  @REQ-DEV-012
  Scenario: Dev mode has a real user and ignores credentials
    Given the server runs "serve --dev-mode --bind 127.0.0.1:8080"
    When a caller with a valid token for tenant "acme" with role "viewer" requests GET /me
    Then the response has subject "dev", tenant "demo" and role "user"
    And tenant "demo" has exactly one user with subject "dev"

  @REQ-DEV-013
  Scenario: The warning interval is 60 seconds
    When the dev mode warning is scheduled
    Then it repeats every 60 seconds

  @REQ-DEV-014
  Scenario: Dev mode can run as a viewer
    Given the server runs "serve --dev-mode --dev-role viewer --bind 127.0.0.1:8080"
    When a caller requests GET /me
    Then the response has subject "dev", tenant "demo" and role "viewer"
    And a request to an operation that needs role "user" gets 403

  @REQ-DEV-014
  Scenario Outline: The dev role is restricted
    When I start "<command>"
    Then the process exits with a non-zero status

    Examples:
      | command                                      |
      | serve --dev-role viewer                      |
      | serve --dev-mode --dev-role admin            |
      | serve --dev-mode --dev-role                  |
