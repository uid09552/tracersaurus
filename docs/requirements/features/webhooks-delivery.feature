# Scenarios of REQ-WHK approved by the user, 2026-12-26 (docs/designs/webhooks.md).
# Requirements: ../webhooks.md
# The delivery scenarios are run as named tests of the worker in backend/apps/service (REQ-WHK-005
# to 008); the change history is written by the database (backend/crates/infrastructure/tests).
Feature: Webhook delivery

  Background:
    Given the operator allows the webhook host "hooks.example.com"
    And I am a "user" of tenant "acme" in a session

  @REQ-WHK-005
  Scenario: The receiver can check the signature
    Given a delivery is waiting
    When the worker sends it
    Then the signature matches the body, the time and the secret of the webhook
    And after the answer 204 the delivery is "succeeded"

  @REQ-WHK-006
  Scenario: A webhook that is switched off
    Given a delivery is waiting and its webhook is switched off
    When the worker takes it
    Then nothing is sent and the delivery is "failed" with the reason "switchedOff"

  @REQ-WHK-006
  Scenario: A webhook pauses itself
    Given two deliveries in a row have failed for good
    When a third one fails for good
    Then the webhook is not active

  @REQ-WHK-006
  Scenario: A hanging receiver does not block others
    Given the receiver of tenant "globex" does not answer and has 50 waiting deliveries
    When "acme" uploads an SBOM and records a release
    Then the SBOM is parsed and the delivery of "acme" is sent before those of "globex" are done

  @REQ-WHK-006
  Scenario: A receiver that is down
    Given the receiver answers 503
    When the worker has tried 10 times
    Then the delivery is "failed" with status code 503

  @REQ-WHK-007
  Scenario Outline: An allowed name that points inside
    Given "hooks.example.com" resolves to "<ip>"
    When the worker sends a delivery
    Then no connection is made and the reason is "address not allowed"
    Examples:
      | ip               |
      | 127.0.0.1        |
      | 169.254.169.254  |
      | 10.0.0.5         |
      | ::ffff:127.0.0.1 |
      | fd00:ec2::254    |

  @REQ-WHK-007
  Scenario: Redirects are not followed
    Given the receiver answers 302 to "https://other.example.net/"
    When the worker sends a delivery
    Then the reason is "redirect" and "other.example.net" is not called

  @REQ-WHK-008
  Scenario: See what was sent
    Given a delivery of 31 days ago and one of today that got 503
    When the worker has cleaned up and I list the deliveries
    Then only today's is listed, with status code 503

  @REQ-WHK-011
  Scenario: An address change leaves a trace
    When I change only the path of the address of "relay"
    Then the change history shows a change of the webhook "relay" without the address
