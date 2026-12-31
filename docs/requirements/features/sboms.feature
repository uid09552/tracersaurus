# Status: Proposed. Approver: — (record name and date on approval). Requirements: ../sboms.md
Feature: SBOM upload and parsing

  Background:
    Given I am a "user" of tenant "acme"
    And the project "shop" has service "orders" with version "3.4.0"

  @REQ-SBOM-001
  Scenario Outline: A supported SBOM is stored and parsed
    When I upload the fixture "<fixture>" to "orders 3.4.0"
    Then the response status is 202
    And the revision is "pending"
    When the worker has processed the queue
    Then the revision is "parsed" with <count> components
    And the revision is current
    And the dependencies of "orders 3.4.0" are the fixture's direct components with origin "sbom"

    Examples:
      | fixture                     | count |
      | cyclonedx-1.4-orders.json   | 3     |
      | cyclonedx-1.6-orders.json   | 3     |
      | cyclonedx-1.7-orders.json   | 3     |
      | spdx-2.3-orders.json        | 3     |

  @REQ-SBOM-002
  Scenario: Re-uploading the current file changes nothing
    Given the fixture "cyclonedx-1.6-orders.json" is the current revision of "orders 3.4.0"
    When I upload the fixture "cyclonedx-1.6-orders.json" to "orders 3.4.0" again
    Then the response status is 200
    And the response is the current revision
    And "orders 3.4.0" has 1 revision

  @REQ-SBOM-003
  Scenario: Re-uploading an earlier file makes it current again
    Given revision R1 of "orders 3.4.0" is "cyclonedx-1.4-orders.json"
    And revision R2 of "orders 3.4.0" is "cyclonedx-1.6-orders-v2.json" and is current
    When I upload the fixture "cyclonedx-1.4-orders.json" to "orders 3.4.0"
    Then a new revision R3 is current at once with status "parsed"
    And R3 has the same sha256 as R1
    And the tenant stores the file only once

  @REQ-SBOM-004
  Scenario: A failed parse leaves the previous revision current
    Given the fixture "cyclonedx-1.6-orders.json" is the current revision of "orders 3.4.0"
    When I upload the fixture "cyclonedx-broken.json" to "orders 3.4.0"
    And the worker has processed the queue
    Then the new revision is "failed" with an error
    And the current revision is still "cyclonedx-1.6-orders.json"
    And the dependencies of "orders 3.4.0" are unchanged

  @REQ-SBOM-005
  Scenario Outline: Unacceptable uploads are rejected
    When I upload <upload> to "orders 3.4.0"
    Then the response status is <status>
    And "orders 3.4.0" has no revisions

    Examples:
      | upload                                        | status |
      | a CycloneDX file larger than the size limit   | 413    |
      | a file with content type "application/xml"    | 415    |
      | a CycloneDX 1.2 JSON document                 | 422    |
      | an SPDX 2.1 JSON document                     | 422    |

  @REQ-SBOM-006
  Scenario: The stored file is returned unchanged
    Given the fixture "spdx-2.3-orders.json" is the current revision of "orders 3.4.0"
    When I download that revision
    Then the bytes equal the fixture byte for byte
    And getting the revision shows its sha256, size, format "spdx", spec version "2.3" and uploader

  @REQ-SBOM-007
  Scenario Outline: Hostile SBOMs fail safely
    When I upload <file> to "orders 3.4.0"
    And the worker has processed the queue
    Then the new revision is "failed" with a typed error naming the limit
    And the worker is still running

    Examples:
      | file                                              |
      | a CycloneDX file nested deeper than the limit     |
      | a CycloneDX file with more components than allowed |
      | a CycloneDX file with a 10,000-character name      |

  @REQ-SBOM-008 @ui
  Scenario: Uploading in the UI
    When I open the version detail of "orders 3.4.0" and upload "cyclonedx-1.6-orders.json"
    Then I see upload progress
    And then the summary "parsed, 3 components"
    And the revisions list shows the upload with a download link
