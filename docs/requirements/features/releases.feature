# Scenarios of REQ-REL approved by the user, 2026-12-28
# (docs/designs/releases-overview.md). Requirements: ../releases.md
Feature: Releases overview and dependency graph
  One entry per release with its status, and the releases directly before and after it.

  Background:
    Given I am a "viewer" of tenant "acme"
    And today is "2027-01-04" (UTC)
    And the projects "shop" and "platform" have the stages "dev", "qa" and "prod" with "prod" as release-of-record
    And for every service "qa" and "prod" are mandatory and "dev" is optional

  @REQ-REL-001
  Scenario: One entry per release
    Given "checkout 3.4.0" was released to "qa" on "2027-01-02" and is planned for "prod" on "2027-01-08"
    And "cart 2.0.0" is planned for "prod" on "2027-03-01"
    And the archived version "cart 1.9.0" is planned for "prod" on "2027-01-08"
    When I list the releases from "2027-01-01" to "2027-01-31"
    Then I see only "checkout 3.4.0", once, with the stages "dev", "qa" and "prod"
    And its next stage is "prod" on "2027-01-08"

  @REQ-REL-001
  Scenario Outline: Filters and order
    Given "checkout 3.4.0" of "shop" is planned for "prod" on "2027-01-08"
    And "auth 2.8.0" of "platform" is planned for "qa" on "2027-01-07"
    When I list the releases of January 2027 with <query>
    Then I see <releases> in this order

    Examples:
      | query                    | releases                         |
      | nothing else             | "auth 2.8.0", "checkout 3.4.0"   |
      | sort "-date"             | "checkout 3.4.0", "auth 2.8.0"   |
      | project "shop"           | "checkout 3.4.0"                 |
      | stage "qa" of "platform" | "auth 2.8.0"                     |
      | q "AUTH"                 | "auth 2.8.0"                     |

  @REQ-REL-001
  Scenario: Pages
    Given 3 releases planned for "prod" on "2027-01-08"
    When I list the releases of January 2027 two at a time
    Then I see every release once in two pages
    When I use the cursor of the first page with status "released"
    Then the response status is 400

  @REQ-REL-001
  Scenario Outline: Ranges that are refused
    When I list the releases from "<from>" to "<to>"
    Then the response status is 422

    Examples:
      | from       | to         |
      | 2027-01-31 | 2027-01-01 |
      | 2027-01-01 | 2028-03-01 |

  @REQ-REL-002
  Scenario Outline: The status of a release
    Given "checkout 3.4.0" has at "dev" <dev>, at "qa" <qa> and at "prod" <prod>
    Then its status is "<status>"

    Examples:
      | dev      | qa       | prod                       | status   |
      | released | released | planned on "2027-01-08"    | open     |
      | released | released | planned on "2027-01-04"    | open     |
      | released | released | planned on "2027-01-03"    | overdue  |
      | nothing  | released | released                   | released |
      | skipped  | released | released                   | released |
      | nothing  | nothing  | released                   | open     |
      | released | nothing  | nothing                    | open     |
      | released | released | released, then rolled back | open     |

  @REQ-REL-002
  Scenario: Without mandatory stages the release-of-record stage decides
    Given for the service "checkout" every stage is optional
    And "checkout 3.4.0" was released to "dev" only
    And "checkout 3.3.0" was released to "prod" only
    Then "checkout 3.4.0" has the status "open" and "checkout 3.3.0" the status "released"

  @REQ-REL-002
  Scenario: The counts ignore the status filter
    Given in January 2027 there are 2 overdue and 1 released release, and open ones due on "2027-01-10", "2027-01-11" and "2027-01-20"
    When I list the releases of January 2027 with status "overdue"
    Then I see 2 entries
    And the counts are open 3, overdue 2, due soon 1 and released 1

  @REQ-REL-003
  Scenario Outline: A dependency puts a release at risk
    Given "checkout 3.4.0" is planned for "prod" on "2027-01-08" and depends on "auth 2.8.0" of "platform"
    And "auth 2.8.0" has at "prod" <state>
    Then the link has the state "<link>" and at risk is <risk>

    Examples:
      | state                      | link    | risk  |
      | released                   | ready   | false |
      | planned on "2027-01-07"    | waiting | false |
      | planned on "2027-01-08"    | waiting | false |
      | planned on "2027-01-11"    | atRisk  | true  |
      | planned on "2027-01-03"    | atRisk  | true  |
      | nothing                    | atRisk  | true  |
      | released, then rolled back | atRisk  | true  |

  @REQ-REL-003
  Scenario Outline: Stages that do not count against a dependency
    Given "checkout 3.4.0" is planned for "<stage>" on "2027-01-08" and depends on "auth 2.8.0" of "platform"
    And "auth 2.8.0" was released to "prod" only
    Then the link has the state "ready"

    Examples:
      | stage                        |
      | dev                          |
      | qa                           |
      | a stage "platform" lacks     |

  @REQ-REL-003
  Scenario: The stage that is named
    Given "checkout 3.4.0" is planned for "qa" on "2027-01-06" and for "prod" on "2027-01-08" and depends on "auth 2.8.0"
    And "auth 2.8.0" is planned for "qa" on "2027-01-05" and for "prod" on "2027-01-11"
    Then the link has the state "atRisk" and names "prod" with "2027-01-11"

  @REQ-REL-004
  Scenario: Releases before and after
    Given "checkout 3.4.0" depends on "auth 2.8.0", by hand and by its SBOM
    And "checkout 3.4.0" depends on the archived version "mail 1.0.0"
    And "web 4.2.0" depends on "checkout 3.4.0"
    And "checkout 3.4.0" depends on the package "pkg:npm/lodash@4.17.21"
    When I get the release "checkout 3.4.0"
    Then upstream is "auth 2.8.0" with the origins "manual" and "sbom", and "mail 1.0.0" as withdrawn without a state
    And downstream is only "web 4.2.0"

  @REQ-REL-004
  Scenario: Very many dependents
    Given 101 releases depend on "auth 2.8.0"
    When I get the release "auth 2.8.0"
    Then downstream has 100 entries and the answer says that links were cut

  @REQ-REL-010
  Scenario Outline: Another tenant's releases
    Given I am a "viewer" of tenant "globex"
    When I ask over <way> for the release "checkout 3.4.0" of tenant "acme"
    Then it is not found
    When I list the releases of January 2027 over <way>
    Then no release, linked release or count comes from tenant "acme"

    Examples:
      | way  |
      | REST |
      | MCP  |

  @REQ-REL-005 @ui
  Scenario: The tabs
    When I open the Releases page
    Then the tab "Releases" is chosen
    When I choose "Dependency graph" and reload
    Then the tab "Dependency graph" is chosen

  @REQ-REL-005 @ui
  Scenario Outline: Addresses from before the tabs
    When I open "<address>"
    Then the tab "Stage dates" is chosen, also after I clear its filters and reload

    Examples:
      | address                                 |
      | /releases?late=true                     |
      | /releases?from=2027-01-01&to=2027-01-31 |

  @REQ-REL-006 @ui
  Scenario: Filter by a count
    Given 2 overdue and 3 open releases
    When I choose the count "Overdue"
    Then the table shows 2 rows and the URL has "status=overdue"

  @REQ-REL-006 @ui
  Scenario Outline: A row links to its service and its version
    Given the release "checkout 3.4.0"
    When I choose "<link>" in its row
    Then the <page> page opens

    Examples:
      | link     | page    |
      | checkout | service |
      | 3.4.0    | version |

  @REQ-REL-006 @ui
  Scenario: A viewer cannot add a release
    When I open the Releases page
    Then there is neither "New release" nor "Manage dependencies"

  # REQ-REL-011: proposed, not yet approved
  @REQ-REL-011 @ui
  Scenario: A viewer's row menu only opens things
    Given the release "checkout 3.4.0"
    When I right click its row
    Then the menu offers "Open version", "Show dependencies", "Copy link to version" and "Open service" only

  @REQ-REL-011 @ui
  Scenario: A user changes the tags of a version from its row
    Given I am a "user" of tenant "acme"
    And the release "checkout 3.4.0"
    When I choose "Edit version tags" in the menu of its row and save the tag "commit" with the value "abc123"
    Then the row shows the tag

  @REQ-REL-011 @ui
  Scenario: Withdrawing a version asks first
    Given I am a "user" of tenant "acme"
    And the release "checkout 3.4.0"
    When I choose "Withdraw version" in the menu of its row and cancel
    Then nothing is changed
    When I choose it again and confirm
    Then the version is archived and leaves the table

  @REQ-REL-007 @ui
  Scenario Outline: Tags
    Given "checkout 3.4.0" has the tag "docs" with the value "<value>"
    Then the row shows it as <shown>

    Examples:
      | value                       | shown                           |
      | https://wiki.example/r/34   | a link "docs · wiki.example"    |
      | http://ci.example:8080/42   | a link "docs · ci.example:8080" |
      | javascript:alert(1)         | text                            |
      | //evil.example              | text                            |
      | https:evil.example          | text                            |
      | https://user:pw@example.org | text                            |
      | https://@evil.example       | text                            |
      | see https://wiki.example    | text                            |
      | 4f2a9c1                     | text                            |

  @REQ-REL-008 @ui
  Scenario: The side panel
    Given "checkout 3.4.0" depends on "auth 2.8.0", which puts it at risk
    When I open the dependencies of "checkout 3.4.0"
    Then the panel shows "auth 2.8.0" as "At risk" with stage and date
    When I choose "View in dependency graph"
    Then the graph shows "checkout 3.4.0" in the middle

  @REQ-REL-009 @ui
  Scenario: Walk along the graph
    Given the graph shows "checkout 3.4.0" with "auth 2.8.0" before and "web 4.2.0" after it
    When I choose the card "auth 2.8.0"
    Then "auth 2.8.0" is in the middle, has the focus, and "checkout 3.4.0" is after it
    When I go back
    Then "checkout 3.4.0" is in the middle

  @REQ-REL-009 @ui
  Scenario: A release without links
    Given "cart 2.0.0" has no linked releases
    When I open its dependency graph
    Then the page says "No linked releases"
