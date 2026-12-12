# Status: Proposed. Approver: — (record name and date on approval). Requirements: ../stage-events.md
Feature: Stage events
  Release history is append-only. The current state is derived.

  Background:
    Given I am a "user" of tenant "acme"
    And the project "shop" has stages "int", "alpha", "prod" with "prod" as release-of-record
    And the project "shop" has service "orders" with the rule "prod" mandatory
    And "orders" has version "3.4.0"

  @REQ-EVT-001
  Scenario: A planned event sets the planned date
    When I record a "planned" event for "orders 3.4.0" at "prod" with planned date "2027-01-15"
    Then the response status is 201
    And "orders 3.4.0" is "planned" at "prod" with planned date "2027-01-15"

  @REQ-EVT-001
  Scenario: A planned event needs a date
    When I record a "planned" event for "orders 3.4.0" at "prod" without a planned date
    Then the response status is 422

  @REQ-EVT-002
  Scenario: A released event defaults to the server time
    Given the server time is "2027-01-16T09:30:00Z"
    When I record a "released" event for "orders 3.4.0" at "prod" without an actual time
    Then the response status is 201
    And "orders 3.4.0" is "released" at "prod" with actual time "2027-01-16T09:30:00Z"

  @REQ-EVT-003
  Scenario: An optional stage can be skipped
    When I record a "skipped" event for "orders 3.4.0" at "alpha" with reason "hotfix"
    Then the response status is 201
    And "orders 3.4.0" is "skipped" at "alpha"
    And the event has requirementAtEvent "optional"

  @REQ-EVT-003
  Scenario: A mandatory stage cannot be skipped
    When I record a "skipped" event for "orders 3.4.0" at "prod" with reason "hotfix"
    Then the response status is 422
    And "orders 3.4.0" is "notPlanned" at "prod"

  @REQ-EVT-003
  Scenario: A later rule change does not invalidate a past skip
    Given "orders 3.4.0" was skipped at "alpha" with reason "hotfix"
    When I set the rule "alpha" mandatory for "orders"
    Then "orders 3.4.0" is still "skipped" at "alpha"
    And the skip event still has requirementAtEvent "optional"

  @REQ-EVT-004
  Scenario Outline: The state follows the precedence of live events
    Given the live events of "orders 3.4.0" at "alpha" are <events>
    Then "orders 3.4.0" is "<state>" at "alpha"

    Examples:
      | events                                                          | state      |
      | none                                                            | notPlanned |
      | planned "2027-01-10" then planned "2027-01-12"                  | planned    |
      | planned "2027-01-10" then skipped                               | skipped    |
      | skipped then released                                           | released   |
      | planned "2027-01-10" then released                              | released   |

  @REQ-EVT-004
  Scenario: The newest planned event gives the planned date
    Given "orders 3.4.0" was planned for "alpha" on "2027-01-12" and then on "2027-01-10"
    Then "orders 3.4.0" is "planned" at "alpha" with planned date "2027-01-10"

  @REQ-EVT-005
  Scenario: A wrong release is corrected by a superseding event
    Given "orders 3.4.0" was released to "prod" at "2027-01-16T09:30:00Z" as event E1
    When I record a "released" event for "orders 3.4.0" at "prod" at "2027-01-17T07:00:00Z" superseding E1 with reason "wrong date"
    Then the response status is 201
    And "orders 3.4.0" is "released" at "prod" with actual time "2027-01-17T07:00:00Z"
    And E1 is in the history with supersededBy set

  @REQ-EVT-005
  Scenario: A release is retracted by a superseding planned event
    Given "orders 3.4.0" was released to "prod" as event E1
    When I record a "planned" event for "orders 3.4.0" at "prod" with planned date "2027-02-01" superseding E1 with reason "rolled back"
    Then "orders 3.4.0" is "planned" at "prod"
    And "orders 3.4.0" has no release time

  @REQ-EVT-005
  Scenario Outline: Only a live event of the same version and stage can be superseded
    Given <target> as event E1
    When I record a "planned" event for "orders 3.4.0" at "prod" with planned date "2027-02-01" superseding E1 with reason "fix"
    Then the response status is <status>

    Examples:
      | target                                                       | status |
      | "orders 3.4.0" was released to "alpha"                       | 422    |
      | "orders 3.5.0" was released to "prod"                        | 422    |
      | "orders 3.4.0" was released to "prod" and E1 was superseded  | 409    |

  @REQ-EVT-005
  Scenario: A correction needs a reason
    Given "orders 3.4.0" was released to "prod" as event E1
    When I record a "released" event for "orders 3.4.0" at "prod" superseding E1 without a reason
    Then the response status is 422

  @REQ-EVT-006
  Scenario: A second release at the same stage is rejected
    Given "orders 3.4.0" was released to "prod" at "2027-01-16T09:30:00Z"
    When I record a "released" event for "orders 3.4.0" at "prod" at "2027-01-18T09:30:00Z"
    Then the response status is 409

  @REQ-EVT-006
  Scenario: A skip after a release is rejected unless it supersedes
    Given "orders 3.4.0" was released to "alpha"
    When I record a "skipped" event for "orders 3.4.0" at "alpha" with reason "not needed"
    Then the response status is 409

  @REQ-EVT-006
  Scenario: Concurrent releases at the same stage
    When two callers record a "released" event for "orders 3.4.0" at "prod" at the same moment with different idempotency keys
    Then exactly one response status is 201 and the other is 409
    And "orders 3.4.0" has exactly one live released event at "prod"

  @REQ-EVT-007
  Scenario: Replaying the same request returns the original event
    Given I recorded a "planned" event for "orders 3.4.0" at "prod" on "2027-01-15" with idempotency key "ci-run-4711"
    When I send the same request with idempotency key "ci-run-4711" again
    Then the response status is 200
    And the response is the original event
    And "orders 3.4.0" has exactly one event at "prod"

  @REQ-EVT-007
  Scenario: Reusing a key with a different body is a conflict
    Given I recorded a "planned" event for "orders 3.4.0" at "prod" on "2027-01-15" with idempotency key "ci-run-4711"
    When I record a "planned" event for "orders 3.4.0" at "prod" on "2027-01-20" with idempotency key "ci-run-4711"
    Then the response status is 409

  @REQ-EVT-007
  Scenario Outline: The idempotency key is required and bounded
    When I record a "planned" event for "orders 3.4.0" at "prod" on "2027-01-15" with <key>
    Then the response status is 400

    Examples:
      | key                               |
      | no idempotency key                |
      | idempotency key "short"           |
      | an idempotency key of 129 characters |

  @REQ-EVT-008
  Scenario Outline: The source records how the event was made
    Given I am authenticated with <credential>
    When I record a "planned" event for "orders 3.4.0" at "int" on "2027-01-05"
    Then the event has source "<source>" and recordedBy kind "<kind>"

    Examples:
      | credential               | source | kind   |
      | an API key with role user | ci     | apiKey |
      | a JWT with role user      | manual | user   |

  @REQ-EVT-009
  Scenario: Stage order is not enforced
    When I record a "released" event for "orders 3.4.0" at "prod"
    Then the response status is 201
    And "orders 3.4.0" is "notPlanned" at "int"

  @REQ-EVT-010
  Scenario: The full history is kept
    Given "orders 3.4.0" was released to "prod" as event E1
    And E1 was superseded by event E2
    When I list the stage events of "orders 3.4.0"
    Then I see E1 and E2
    And there is no operation that updates or deletes a stage event
