# Status: Approved in the session. Approver: max rgbg, in the session ("Approve the scenarios and build it"; REQ-DSH-009 to 012: "Approve the tree scenarios and build it"; REQ-DSH-013 to 027 and the use of Cytoscape: approved by the repo owner in the design session, as recorded in issue #161). Requirements: ../dashboard.md
Feature: Main dashboard: release train status by stage

  Background:
    Given I am a "user" of tenant "acme"
    And today is "2026-12-14" (UTC)
    And the project "shop" has stages "dev", "qa", "prod" with "prod" as release-of-record
    And the project "shop" has services "orders" and "cart"
    And the release train "RTrain-2026.12" in "shop" runs from "2026-12-01" to "2027-01-31"

  @REQ-DSH-001
  Scenario: The dashboard shows each service version in its stage bar
    Given "orders 2.16.0" was released to "dev" at "2026-12-02T09:00:00Z" and to "qa" at "2026-12-09T09:00:00Z"
    And "cart 1.2.0" has a planned date "2026-12-28" at "prod"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the row "orders" shows version "2.16.0"
    And the "dev" and "qa" bars of "orders" are shown as actual dates
    And the "prod" bar of "cart" is shown as a planned date "2026-12-28"

  @REQ-DSH-002
  Scenario: Unselected stages are hidden from the timeline
    When I open the dashboard for "RTrain-2026.12" in "shop" with only stage "prod" selected
    Then the timeline shows the "prod" columns only
    And the URL contains "stages=prod"

  @REQ-DSH-003
  Scenario: Planned and actual dates are shown separately, with the stage named
    Given "orders 2.16.0" has a planned date "2026-12-20" at "qa" and an actual date "2026-12-22" at "qa"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the "qa" entry of "orders" shows "planned 2026-12-20" and "actual 2026-12-22"
    And no date is shown without its stage name

  @REQ-DSH-004
  Scenario: Selecting a row opens its component details
    Given "orders 2.16.0" is in "RTrain-2026.12"
    When I select the row "orders" on the dashboard
    Then the details panel shows "orders" version "2.16.0"
    And the URL contains the selected version

  @REQ-DSH-005
  Scenario: A viewer sees no create control
    Given I am a "viewer" of tenant "acme"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then there is no "New release" control on the page

  @REQ-DSH-006
  Scenario: A release train with no services shows an empty state
    Given the release train "RTrain-2027.01" in "shop" has no members
    When I open the dashboard for "RTrain-2027.01" in "shop"
    Then the page shows the empty state "No services in this release train yet"

  @REQ-DSH-007
  Scenario: A failed load shows the trace ID
    Given the schedule endpoint fails with status 500 and traceId "abc123"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the page shows the error state with traceId "abc123"

  @REQ-DSH-008
  Scenario: Another tenant's train is not shown
    Given the release train "RTrain-2026.12" belongs to tenant "other"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the response status is 404
    And the page shows no release train data

  @REQ-DSH-009
  Scenario: The details panel shows the direct dependencies of the selected version as a tree
    Given "orders 2.16.0" depends on "payments 3.8.1" and on the package "pkg:npm/lodash@4.17.21"
    When I select the row "orders" on the dashboard
    Then the dependency tree below the table has the root "orders 2.16.0"
    And the root has the children "payments 3.8.1" and "lodash 4.17.21"
    And each child shows its origin "manual" or "sbom"

  @REQ-DSH-010
  Scenario: A node expands one level at a time
    Given "payments 3.8.1" depends on "iam 1.0.0"
    And I selected the row "orders" on the dashboard
    When I expand "payments 3.8.1" in the dependency tree
    Then "iam 1.0.0" is shown below "payments 3.8.1"
    And a node without dependencies has no expand control

  @REQ-DSH-011
  Scenario: A cycle ends the tree
    Given "payments 3.8.1" depends on "orders 2.16.0"
    And I selected the row "orders" on the dashboard
    When I expand "payments 3.8.1" in the dependency tree
    Then "orders 2.16.0" is shown marked "already shown" and has no expand control

  @REQ-DSH-012
  Scenario: No selection, no dependencies and failures have their own states
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the dependency tree area says "Select a service to see its dependencies"
    When I select a row whose version has no dependencies
    Then the dependency tree area shows the empty state "No dependencies"
    When loading the dependencies fails with status 500 and traceId "abc123"
    Then the dependency tree area shows the error state with traceId "abc123"

  @REQ-DSH-013
  Scenario: A user without projects can create one from the dashboard
    Given the tenant "acme" has no projects
    When I open the dashboard
    Then the page shows the empty state "No projects yet"
    And the empty state has the action "New project"
    When I choose "New project"
    Then the project dialog of the Projects page opens

  @REQ-DSH-014
  Scenario: A user without trains can create one from the dashboard
    Given the project "shop" has no release trains
    When I open the dashboard for "shop"
    Then the page shows the empty state "No release trains yet"
    And the empty state has the action "New release train"
    When I create the release train "RTrain-2026.12" from "2026-12-01" to "2027-01-31" in the dialog
    Then the dashboard shows "RTrain-2026.12" as the selected release train
    And the URL contains the new train

  @REQ-DSH-015
  Scenario: A train without services offers to add some
    Given the release train "RTrain-2027.01" in "shop" has no members
    When I open the dashboard for "RTrain-2027.01" in "shop"
    Then the page shows the empty state "No services in this release train yet"
    And the empty state has the action "Add service versions" that opens the train page

  @REQ-DSH-016
  Scenario: A viewer sees the empty states without creation actions
    Given I am a "viewer" of tenant "acme"
    And the project "shop" has no release trains
    When I open the dashboard for "shop"
    Then the page shows the empty state "No release trains yet"
    And the empty state has no action
    And the empty state says "Ask a user of your tenant to create one"

  @REQ-DSH-017
  Scenario: The release table is a tree of service versions and their dependencies
    Given "orders 2.16.0" is in "RTrain-2026.12" and depends on the service versions "payments 3.8.1" and "iam 1.0.0"
    And "orders 2.16.0" depends on the package "pkg:npm/lodash@4.17.21"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the row "orders" has an expand control
    When I expand the row "orders"
    Then the rows "payments" and "iam" are shown below "orders", indented one level, with their versions
    And no row is shown for the package "lodash"

  @REQ-DSH-017
  Scenario: Dependencies are read when a row is expanded
    Given "cart 5.1.0" is in "RTrain-2026.12" and has no dependencies
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the row "cart" has an expand control
    And no dependencies have been read
    When I expand the row "cart"
    Then the row "cart" has no expand control

  @REQ-DSH-017
  Scenario: A failed read of a row's dependencies is shown
    Given reading the dependencies of "orders 2.16.0" fails with status 503 and traceId "abc123"
    When I open the dashboard for "RTrain-2026.12" in "shop" and expand the row "orders"
    Then the failure is shown with "abc123"
    And the row "orders" keeps its expand control

  @REQ-DSH-018
  Scenario: A dependency row shows its own stage bars
    Given "payments 3.8.1" was released to "dev" at "2026-12-04T09:00:00Z"
    And "orders 2.16.0" depends on the service version "payments 3.8.1"
    When I open the dashboard and expand the row "orders"
    Then the "dev" bar of "payments" is shown as an actual date "2026-12-04"

  @REQ-DSH-019
  Scenario: Selecting a dependency row shows its details
    Given "orders 2.16.0" depends on the service version "payments 3.8.1"
    When I open the dashboard, expand the row "orders" and select the row "payments"
    Then the details panel shows "payments" version "3.8.1"
    And the URL contains the selected version

  @REQ-DSH-020
  Scenario: A dependency that is already on the path is not expanded again
    Given "orders 2.16.0" depends on "payments 3.8.1", and "payments 3.8.1" depends on "orders 2.16.0"
    When I open the dashboard and expand "orders", then "payments"
    Then "orders" is shown below "payments" marked "already shown" and has no expand control

  @REQ-DSH-021
  Scenario: The timeline places each bar by its date within the train's window
    Given the release train "RTrain-2026.12" runs from "2026-12-01" to "2027-01-31"
    And "orders 2.16.0" has a planned date "2026-12-28" at "prod"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the timeline has one column per week from "2026-12-01" to "2027-01-31", labelled with the first day of the week as day-month, such as "30-11"
    And stage bands above the weeks name the selected stages
    And the "prod" bar of "orders" lies in the week of "2026-12-28"
    And the timeline marks today "2026-12-14"
    And the table of stage dates stays available as the text alternative

  @REQ-DSH-022
  Scenario: The overview shows how far the train is, stage by stage
    Given "orders 2.16.0" was released to "dev" and "qa", and has a planned date "2026-12-29" at "prod"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the overview names the train "RTrain-2026.12"
    And "dev" and "qa" are shown as done
    And "prod" is shown as expected on "2026-12-29"

  @REQ-DSH-022
  Scenario: A member that skipped a stage does not hold the train back
    Given "orders 2.16.0" was released to "qa" and "prod"
    And "search 1.3.0" skipped "qa" and was released to "prod"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then "qa" and "prod" are shown as done
    And the train is shown as "Released"

  @REQ-DSH-022
  Scenario: A stage that every member skipped shows as skipped
    Given every member of "RTrain-2026.12" skipped "qa" and was released to "prod"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then "qa" is shown as skipped
    And the train is shown as "Released"

  @REQ-DSH-023
  Scenario: Related releases list the other trains of the project
    Given the project "shop" has the release trains "RTrain-2026.11" and "RTrain-2026.10"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the overview lists "RTrain-2026.11" and "RTrain-2026.10" with their dates
    When I choose "RTrain-2026.11"
    Then the dashboard shows "RTrain-2026.11" as the selected release train

  @REQ-DSH-024
  Scenario: A failed load of the overview shows the trace ID without hiding the table
    Given listing the release trains fails with status 500 and traceId "abc123"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the overview shows the error state with traceId "abc123"
    And the release table is still shown

  @REQ-DSH-025
  Scenario: The dependency graph shows the selected service version and its service dependencies
    Given "orders 2.16.0" depends on the service versions "payments 3.8.1" and "iam 1.0.0"
    And "payments 3.8.1" depends on "iam 1.0.0"
    When I select the row "orders" on the dashboard
    Then the dependency graph has the nodes "orders 2.16.0", "payments 3.8.1" and "iam 1.0.0"
    And the graph has the edges "orders to payments", "orders to iam" and "payments to iam"
    And the node "orders 2.16.0" is marked as selected

  @REQ-DSH-026
  Scenario: The component view adds the packages
    Given "orders 2.16.0" depends on the service version "payments 3.8.1" and on the package "pkg:npm/lodash@4.17.21"
    When I select the row "orders" and choose the "Component view" of the dependency graph
    Then the graph has the node "lodash 4.17.21"
    And the "Service view" has no package nodes

  @REQ-DSH-027
  Scenario: The graph is loaded on demand and has a text alternative
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the graph code is not requested until a service version is selected
    And the dependency tree stays available as the text alternative of the graph

  # REQ-DSH-028 to 031 are proposed and need approval before they count as approved.
  @REQ-DSH-028
  Scenario: The details panel summarises the current SBOM
    Given "orders 2.16.0" has a current SBOM with 42 components
    When I select the row "orders" on the dashboard
    Then the details panel shows the SBOM summary with "42" components
    And the summary links to the version page
    When I select a row whose version has no SBOM
    Then the details panel shows no SBOM summary

  @REQ-DSH-029
  Scenario: A user opens a context menu on a release table row
    When I open the dashboard for "RTrain-2026.12" in "shop"
    And I right-click the row "orders"
    Then a menu offers "Open version", "Edit service" and "Manage release train members"
    When I choose "Edit service"
    Then the service page of "orders" opens
    When I press the context-menu key on the focused row "cart" and then Escape
    Then the menu opens and closes again

  @REQ-DSH-029
  Scenario: A viewer's row menu has read-only actions
    Given I am a "viewer" of tenant "acme"
    When I open the dashboard for "RTrain-2026.12" in "shop" and right-click the row "orders"
    Then a menu offers "Open version" and "Open service" and nothing that changes data

  @REQ-DSH-030
  Scenario: A context menu on the empty area offers to create things
    When I open the dashboard for "RTrain-2026.12" in "shop" and right-click the empty area
    Then a menu offers "New release train", "New release" and "New project"
    When I choose "New release train"
    Then the release train dialog opens

  @REQ-DSH-031
  Scenario: A context menu on a release train of the overview
    Given the project "shop" has the release trains "RTrain-2026.11" and "RTrain-2026.10"
    When I open the dashboard for "RTrain-2026.12" in "shop" and right-click "RTrain-2026.11" in the related releases
    Then a menu offers "Open release train" and "Edit release train"
    When I choose "Edit release train"
    Then the release train page of "RTrain-2026.11" opens

  @REQ-DSH-034
  Scenario: The release trains are listed as bars and can be chosen
    Given the project "shop" has the trains "RTrain-2026.12" and "RTrain-2027.01"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the train panel lists both trains with their status
    When I choose "RTrain-2027.01" in the panel
    Then the dashboard shows "RTrain-2027.01"

  @REQ-DSH-035
  Scenario: The date range of the train panel
    Given the dashboard shows the train panel
    When I choose "2W"
    Then the range covers 14 days from the Monday of this week
    When I choose "Custom" and set the range "2026-12-01" to "2026-12-31"
    Then the range text reads "Dec 1 – Dec 31"

  @REQ-DSH-036
  Scenario: The train panel can be hidden, and the browser remembers it
    Given the dashboard shows the train panel
    When I hide the panel and reload the page
    Then the panel stays hidden and names the selected train
    When I show the panel
    Then the trains are listed again

  @REQ-DSH-037
  Scenario: The train panel shows the stages of each train in color
    Given "RTrain-2026.12" has members with "dev" done on "2026-12-02", "qa" done on "2026-12-09" and "prod" planned for "2026-12-28"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    And I set the panel range to "2026-11-25" to "2026-12-31"
    Then the row of "RTrain-2026.12" shows the spans "dev", "qa" and "prod" in their stage colors
    And the span "prod" is lighter than "dev"

  @REQ-DSH-038
  Scenario: The shown train is remembered and preselected
    Given I chose "RTrain-2026.11" in the project "shop"
    When I open the dashboard for "shop" without a train in the URL
    Then the dashboard shows "RTrain-2026.11"
    When the URL names "RTrain-2026.12"
    Then the dashboard shows "RTrain-2026.12"

  @REQ-DSH-039
  Scenario: A hidden train panel offers a drop-down
    Given the dashboard shows the train panel
    When I hide the panel
    Then a drop-down lists the trains with the selected one chosen
    When I choose "RTrain-2027.01" in the drop-down
    Then the dashboard shows "RTrain-2027.01"

  @REQ-DSH-040
  Scenario: The train panel shows milestones with their date
    Given "RTrain-2026.12" has the milestone "code-freeze" planned for "2026-12-20"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the row of "RTrain-2026.12" shows a marker with the date "20 Dec"
    And member stage windows come from the timeline request

  @REQ-DSH-043
  Scenario: Milestone dates take precedence for a stage
    Given the project has an active stage "PROD"
    And the train has milestones "PROD week start" on "2027-01-11" and "PROD week end" on "2027-01-17"
    And the train has different member-derived PROD dates
    When the train panel includes those dates
    Then its PROD bar runs from "11-01-2027" through "17-01-2027" and is labeled as milestone-derived

  @REQ-DSH-044
  Scenario: Whole stage names can share one milestone
    Given the project has active stages "ALPHA" and "PROD"
    And the train has milestone "alpha/PROD checkpoint" on "2027-01-12"
    When the train panel shows that train
    Then ALPHA and PROD each have a one-day bar on "12-01-2027"
    And "PRODUCTION" and "PROD_2" do not match PROD
    And stages without matching milestones retain member-derived spans

  @REQ-DSH-045
  Scenario: Overlapping stage bars remain accessible
    Given a train has two overlapping stage spans
    When the train panel shows those spans
    Then both stage names are visible and their full dates and sources are accessible in a train-stage table

  @REQ-DSH-045
  Scenario: A milestone read fails for one train
    Given the milestone read for one train fails
    When the train panel is shown
    Then its member-date bars remain labeled and milestone stage information is marked unavailable with any trace ID
    And retry is offered and successful trains remain unchanged

  @REQ-DSH-045
  Scenario: Timeline data is truncated
    Given the timeline response is truncated
    When the train panel is shown
    Then a warning identifies omitted data and suggests narrowing the range

  @REQ-DSH-045
  Scenario: A project changes while requests are in flight
    Given requests for a previous project are in flight
    When I switch projects and the old requests complete
    Then no old project results appear in the current project

  @REQ-DSH-041
  Scenario: The train panel has month and week headers
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the train panel shows a band per month, such as "December 2026"
    And a column per week with its number and dates, such as "Week 51" and "14–20 Dec"

  @REQ-DSH-042
  Scenario: Milestones are speech bubbles that do not overlap
    Given "RTrain-2026.12" has the milestones "code-freeze" on "2026-12-15", "staging-gate" on "2026-12-16" and "go-live" on "2026-12-17"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then each milestone is a speech bubble with its date and name, above the bars of the train
    And no bubble overlaps another

  @REQ-DSH-033
  Scenario: A stage bar shows its date
    Given "orders 2.16.0" was released to "dev" on "2026-12-02" and has a planned date "2026-12-28" at "prod"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the "dev" bar of "orders" shows "02-12"
    And the "prod" bar of "orders" shows "28-12"

  @REQ-DSH-032
  Scenario: The overview names the status of the train
    Given "orders 2.16.0" was released to "dev" and "qa", and has a planned date "2026-12-29" at "prod"
    When I open the dashboard for "RTrain-2026.12" in "shop"
    Then the overview shows the status "On Track"
    When the planned date of "prod" is "2026-12-10"
    Then the overview shows the status "Delayed"
    When every stage has an actual date
    Then the overview shows the status "Released"

  @REQ-DSH-046 @ui
  Scenario: The time views start at today and keep their names
    Given a release train whose weeks do not fit the window and include today
    When I open its dashboard
    Then today is in view in the release trains and in the services
    When I scroll the days
    Then the train names, service names and versions stay in place

  @REQ-DSH-047 @ui
  Scenario: A wide window is used
    Given a window 2560 pixels wide
    When I open the dashboard
    Then the page is as wide as the window next to the navigation

