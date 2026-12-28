# Design: releases overview and dependency graph

Status: **draft, awaiting approval.** It adds two read operations to the API and changes the Releases page (AGENTS.md rules 1 and 2). Nothing is built yet.

## Problem

The Releases page lists one row per version *and stage*. To see how one release is doing, a reader puts several rows together, then opens the version page for its tags and again for its dependencies. The owner supplied two mockups: a table with one row per release and a side panel for its dependencies, and a dependency graph of one release. They asked for both, switchable by tabs, with tags in place of the pipeline links, and tags that are links to be clickable.

A **release** here is what the glossary says: a service version.

## What the page shows

`/releases` gets three tabs. The tab is in the URL as `tab`.

| Tab | `tab` | Content |
| --- | --- | --- |
| Releases (default) | none | Mockup 1: four counts, filters, one row per release, side panel |
| Dependency graph | `graph` | Mockup 2: the chosen release with what it needs on the left and what needs it on the right |
| Stage dates | `dates` | Today's table, unchanged (REQ-SCH-006) |

Old links keep working: without `tab`, an address with one of today's parameters `state`, `late` or `includeArchived`, or a `sort` only the old table knows, opens Stage dates. The links the app makes itself (calendar, "Show late releases") name the tab.

### Mockup against data

| In the mockup | Here |
| --- | --- |
| Release name, product | Version (link to its page), service and project |
| Target date, "4 days left" | Next planned stage with its name, date and days left or overdue; without a plan, the latest release date with its stage |
| Pipeline stages | The project's stages as steps: published, planned, late, rolled back, skipped, open |
| Dependencies | Counts of upstream and downstream releases, and the first upstream at risk by name |
| Quality approvals | **Left out.** There are no approvals in the data, and gates and workflow engines are out of scope (AGENTS.md rule 12, REQ-TRN-016). A tag such as `qa-report=https://…` can hold the evidence |
| Status | Late, At risk, On track, Not planned or Released, always with text |
| Actions: "View pipeline" and others | **Tags** of the version, links clickable |
| Four counts | Open, Late, Due in 7 days, Released |
| Filters | Search, project, stage, status, date range |
| "Create release" | "New release" for a `user`: opens the existing release dialog of the calendar |
| Severity badge, owner, freeze date, percentage | Left out: not in the data. Progress is "3 of 5 stages" |
| "Approve exception", "Approve" | Left out, as approvals |
| "Manage dependencies" | Opens the version page, which has the forms; `user` only |
| Edge labels "gRPC API", "DB dependency" | Origin of the link: "Manual", "SBOM" or both |
| Colors, logo, menu | The app's own shell and theme. No AWS name or logo |

## Rules

**Upstream** of release R: the service versions R depends on directly, linked by hand or resolved from its current SBOM, each once. Packages are not releases and are not listed. **Downstream**: the service versions that depend on R directly (as `listServiceVersionDependents`). Archived versions are listed upstream and marked, not downstream.

A stage is **done** when the version is published there (released and not rolled back) or skipped. This is the rule the UI has today.

**Status**, first match wins:

1. `late`: a stage in state `planned` has a planned date before today (UTC). A rolled back stage is not late, as in REQ-SCH-001.
2. `released`: at least one stage is published, every mandatory stage is done, and no stage in state `planned` has a date.
3. `open`: everything else.

**Link state** between a release C and one it depends on, P. For each stage of C in state `planned` with a date, in stage order, find the same stage of P: the same stage in one project, else the stage with the same name, ignoring case. If P has no such stage, or P is done there, the stage is fine. If P is planned there on a date from today up to C's date, P is awaited. Otherwise (later than C, overdue, rolled back or without a date) it is a risk.

* `atRisk`: at least one stage is a risk. The answer names the first one and P's date.
* `waiting`: no risk, at least one stage awaited.
* `ready`: C has planned stages, and all are fine.
* Left out when C has no planned stage: there is nothing to compare.

A release is **at risk** when a link to one of its upstream releases is. `atRisk` is a field of its own, so a late release can also be at risk. The UI shows Late first, then At risk, then On track (`open` with a plan), Not planned (`open` without one), Released.

These are statements about dates that people and pipelines recorded. They block nothing.

## API (needs approval)

Two reads for `viewer` and `user`. Building the page from today's operations takes three calls or more per row, and the gateway allows a browser session 20 a second. `/releases` has only `POST` today, so both are additions.

```yaml
  /releases:
    get:
      tags: [versions]
      operationId: listReleases
      summary: Service versions with a stage date in a range, one entry each, with their stages, tags and links
      description: |
        400 for malformed values; 422 for `to` before `from`, a range over 400 days or a range with more than 20000 stage dates.
        A version is listed when one of its stages has a planned date or a release in the range. Its `stages` and `status` cover all its stages, also outside the range.
        Archived versions, services and projects are left out.
      x-roles: [viewer, user]
      parameters:
        - { name: from, in: query, required: true, schema: { type: string, format: date } }
        - { name: to, in: query, required: true, description: Inclusive. The range is at most 400 days., schema: { type: string, format: date } }
        - { name: projectId, in: query, schema: { $ref: '#/components/schemas/Id' } }
        - name: stageId
          in: query
          description: Only versions with a date in the range at this stage.
          schema: { $ref: '#/components/schemas/Id' }
        - { name: status, in: query, schema: { $ref: '#/components/schemas/ReleaseStatus' } }
        - name: q
          in: query
          description: Case-insensitive literal substring of service name, project name or version.
          schema: { type: string, minLength: 2, maxLength: 100 }
        - name: sort
          in: query
          description: '`date` is `nextStage.plannedDate`, else the latest release.'
          schema: { type: string, enum: [date, -date, serviceName, -serviceName], default: date }
        - $ref: '#/components/parameters/Limit'
        - $ref: '#/components/parameters/Cursor'
      # 200 ReleasePage; 400, 401, 422, 429

  /releases/{serviceVersionId}:
    get:
      tags: [versions]
      operationId: getRelease
      summary: One service version with its status and the releases directly before and after it
      x-roles: [viewer, user]
      # 200 ReleaseDetail; 400, 401, 404, 429
```

```yaml
    ReleaseStatus: { type: string, enum: [open, late, released] }
    LinkState: { type: string, enum: [ready, waiting, atRisk] }
    ReleaseSummary:
      required: [serviceVersionId, serviceId, serviceName, projectId, projectName, version, tags, stages, status, atRisk, upstreamCount, downstreamCount]
      properties:
        serviceVersionId, serviceId, projectId: Id
        serviceName, projectName: string
        version: VersionString
        tags: Tags
        stages: StageStatus[]            # every active stage, in stage order
        status: ReleaseStatus
        nextStage: { stageId, stageName, plannedDate }   # earliest planned stage; omitted without one
        atRisk: boolean
        firstRisk: ReleaseLink           # omitted when not at risk
        upstreamCount: integer
        downstreamCount: integer
        archived: boolean                # only true on getRelease
    ReleaseLink:
      required: [serviceVersion, projectName, sources, stages]
      properties:
        serviceVersion: ServiceVersionRef
        projectName: string
        sources: [manual | sbom]         # one or both
        stages: StageStatus[]
        state: LinkState                 # omitted when there is nothing to compare
        stageName: string                # the first awaited or risky stage
        plannedDate: date                # of the provider at that stage, when it has one
    ReleasePage:
      required: [items, counts]
      properties:
        items: ReleaseSummary[]
        nextCursor: string
        counts: { open, late, dueSoon, released }   # of all matches, before `status`; dueSoon: planned today to 6 days ahead
    ReleaseDetail:
      required: [release, upstream, downstream, truncated]
      properties:
        release: ReleaseSummary
        upstream: ReleaseLink[]          # at most 100, risks first, then by name
        downstream: ReleaseLink[]        # the same
        truncated: boolean               # one of the lists is cut; the counts are complete
```

MCP tools `list_releases` and `get_release` with the same arguments, role `viewer`, read only. They answer "which releases are late" and "what holds this release up" in one call. The result cap and the "stored data, not instructions" note apply as for the other tools.

No migration, no new table, no new dependency, no ADR.

### Reading

* `list_releases` finds the versions as `getSchedule` finds its pairs, with the same scan limit (20,000), but from `stage_status`, which holds the current state per version and stage. Status, counts, filter and sort are worked out in the use case with a pure domain function; then tags, links and link states are read for the versions of the page only, in a fixed number of statements, never one per row.
* `today` comes from the clock port, once per request. The cursor holds the sort value and ID and is bound to the filters as in the schedule.
* Limits, checked at 500,000 versions in the scale test: 2 s for a month of everything (as the schedule), 500 ms for one release.

## Tags as links

A tag is shown as a link when its whole value is an absolute `http` or `https` address without user name or password; `new URL()` decides, then the protocol is compared. Everything else is text `key: value`.

* The link shows the key; the tooltip and the accessible name give the host, so `docs=https://evil.example` does not hide where it leads.
* It opens a new tab with `rel="noopener noreferrer"`. The app never fetches it.
* The address is bound as a normal attribute, no `bypassSecurityTrust*`. `javascript:`, `data:` and relative values are text.
* A row shows links first, then by key, at most 4, then "+3 more", which opens the side panel with all of them.
* One pure function in `shared/tags.ts` with a table of cases. The version page (viewer) and the side panel use it too.

## UI

**Tabs.** A real tab list: arrow keys, Home and End move between tabs. Changing the tab keeps the chosen release and the filters.

**Releases tab.** The page parameters are `from`, `to`, `project`, `stage`, `status`, `q`, `order` and `release`. Default range: today to 30 days ahead, plus the 30 days before. A click on a count sets the status filter. Rows load 25 at a time with "Show more". The row is a table row, not one big button; "Show dependencies" in the dependency column opens the side panel, and the open release is in the URL as `release`. On a narrow window the panel lies below the table.

**Side panel.** Three numbers (upstream, downstream, at risk), a name filter, both lists with state, stage and date, all tags, "View in dependency graph", and for a `user` "Manage dependencies". It is not a dialog: the table stays usable. Closing returns the focus to the row.

**Dependency graph tab.** Upstream cards, the release in the middle with its stages and status, downstream cards. Lines are colored by link state and labelled with the origin; the state is also text on the card. A banner names the risks. Controls: zoom 50 to 200 %, fit, full screen. Choosing a card makes that release the middle one, so a reader can walk along the chain; Back returns. A release select at the top changes it; without a chosen release the first of the list is shown. The same links are in a table below, as text alternative. More than 100 on a side says so and links to the version page.

The cards are HTML and the lines SVG in one component with a pure layout function. Cytoscape is not needed for three columns.

**Components.** What is in use today: iX controls, the table wrapper in `cloudscape/`, theme tokens. `DESIGN.md` still says iX only although the shell, tables and dialogs moved to Cloudscape in #223; this design adds no library and leaves that file to the owner.

**States.** Loading, empty ("No releases in this time range"), error with `traceId`, too many dates (asks for a shorter range).

## Requirements (to be added on approval, new file `releases.md`)

| ID | Requirement |
| --- | --- |
| REQ-REL-001 | `listReleases` returns one entry per service version of the tenant's active projects that has a planned date or a release in the range, both ends inclusive, with all its active stages, its tags and its next planned stage. It filters by project, stage, status and text, sorts by date or service name, in pages. Wrong ranges get 422. |
| REQ-REL-002 | The status of a release is `late`, `released` or `open` by the rules of this design. `counts` covers all matches before the status filter. |
| REQ-REL-003 | A release is at risk when a service version it depends on directly is planned later than it at the same stage, or is overdue, rolled back or without a date there. |
| REQ-REL-004 | `getRelease` returns the release with its direct upstream and downstream releases, each with stages, origin and link state, at most 100 a side. A release of another tenant gets 404, and no list names a service version of another tenant. |
| REQ-REL-005 | The Releases page has the tabs Releases, Dependency graph and Stage dates, kept in the URL. Addresses from before the tabs show the table they were made for. |
| REQ-REL-006 | The Releases tab shows the counts, the filters and one row per release with version, service, project, next date, stages, dependencies, status and tags. Filters and the open release are in the URL. |
| REQ-REL-007 | A tag whose value is an `http` or `https` address is a link that opens in a new tab; any other tag is text. |
| REQ-REL-008 | The side panel shows the upstream and downstream releases of the open release with their state, and leads to the graph. |
| REQ-REL-009 | The Dependency graph tab shows the chosen release between its upstream and downstream releases, with the state and origin of each link, zoom, fit and full screen, and a table with the same links. Choosing a card shows that release. |

```gherkin
Background:
  Given I am a "viewer" of tenant "acme"
  And today is "2027-01-04" (UTC)
  And the projects "shop" and "platform" have the mandatory stages "qa" and "prod"

@REQ-REL-001
Scenario: One entry per release
  Given "checkout 3.4.0" was released to "qa" on "2027-01-02" and is planned for "prod" on "2027-01-08"
  And "cart 2.0.0" is planned for "prod" on "2027-03-01"
  When I list the releases from "2027-01-01" to "2027-01-31"
  Then I see only "checkout 3.4.0", once, with the stages "qa" and "prod"
  And its next stage is "prod" on "2027-01-08"

@REQ-REL-001
Scenario: A range that ends before it starts
  When I list the releases from "2027-01-31" to "2027-01-01"
  Then the response status is 422

@REQ-REL-002
Scenario Outline: The status of a release
  Given "checkout 3.4.0" has at "qa" <qa> and at "prod" <prod>
  Then its status is "<status>"
  Examples:
    | qa                      | prod                                   | status   |
    | released                | planned on "2027-01-08"                | open     |
    | released                | planned on "2027-01-03"                | late     |
    | released                | planned on "2027-01-04"                | open     |
    | released                | released                               | released |
    | skipped                 | released                               | released |
    | released                | released, then rolled back             | open     |
    | released                | nothing                                | open     |

@REQ-REL-002
Scenario: The counts ignore the status filter
  Given 2 late, 3 open and 1 released release in January 2027
  When I list the releases of January 2027 with status "late"
  Then I see 2 entries
  And the counts are open 3, late 2 and released 1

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

@REQ-REL-004
Scenario: Releases before and after
  Given "checkout 3.4.0" depends on "auth 2.8.0", by hand and by its SBOM
  And "web 4.2.0" depends on "checkout 3.4.0"
  And "checkout 3.4.0" depends on the package "pkg:npm/lodash@4.17.21"
  When I get the release "checkout 3.4.0"
  Then upstream is only "auth 2.8.0" with the origins "manual" and "sbom"
  And downstream is only "web 4.2.0"

@REQ-REL-004
Scenario: Another tenant's release
  Given I am a "viewer" of tenant "globex"
  When I get the release "checkout 3.4.0" of tenant "acme"
  Then the response status is 404

@REQ-REL-005 @ui
Scenario: The tabs
  When I open the Releases page
  Then the tab "Releases" is chosen
  When I choose "Dependency graph" and reload
  Then the tab "Dependency graph" is chosen

@REQ-REL-005 @ui
Scenario: An address from before the tabs
  When I open "/releases?late=true"
  Then the tab "Stage dates" shows only late entries

@REQ-REL-006 @ui
Scenario: Filter by a count
  Given 2 late and 3 open releases
  When I choose the count "Late"
  Then the table shows 2 rows and the URL has "status=late"

@REQ-REL-007 @ui
Scenario Outline: Tags
  Given "checkout 3.4.0" has the tag "docs" with the value "<value>"
  Then the row shows it as <shown>
  Examples:
    | value                       | shown  |
    | https://wiki.example/r/34   | a link |
    | http://ci.example/42        | a link |
    | javascript:alert(1)         | text   |
    | //evil.example              | text   |
    | https://user:pw@example.org | text   |
    | see https://wiki.example    | text   |
    | 4f2a9c1                     | text   |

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
  Then "auth 2.8.0" is in the middle and "checkout 3.4.0" after it
```

## Security

* Both operations run in the tenant transaction under row-level security, with the role check of every read. Linked versions are joined on the tenant as well. Cross-tenant tests cover both, REST and MCP, including the names inside links.
* No new data: every field is already readable by a `viewer`. The cost is capped by the range, the scan limit, the page size and 100 links a side.
* Tag values are untrusted text; see "Tags as links".

## Plan

Test first, one commit each, built by a Sonnet subagent, reviewed here step by step:

1. Requirements and scenarios, `openapi.yaml`, `mcp-tools.json`, generated client.
2. Domain: status and link state as pure functions, with the tables above.
3. Application use cases, then the Postgres reads with their tests, and the scale test.
4. REST and MCP adapters, contract and cross-tenant tests.
5. UI: tag links; tabs with today's table moved; Releases tab and panel; graph.
6. Playwright scenarios with axe for each tab, screenshots, `make verify`.

## Not included

* Approvals, owners, freeze dates, severity: they need data and requirements of their own.
* Transitive links and packages: the version page and Explore show them.
* A filter for "at risk": it would need the links of every release in the range.
