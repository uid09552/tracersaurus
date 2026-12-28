# Design: releases overview and dependency graph

Status: **awaiting approval.** It adds two read operations to the API and changes the Releases page (AGENTS.md rules 1 and 2). Nothing is built yet. Reviewed by three fresh-context reviewers: [releases-overview.md.review.md](releases-overview.md.review.md).

## Problem

The Releases page lists one row per version *and stage*. To see how one release is doing, a reader puts several rows together, then opens the version page for its tags and again for its dependencies. The owner supplied two mockups: a table with one row per release and a side panel for its dependencies, and a dependency graph of one release. They asked for both, switchable by tabs, with tags in place of the pipeline links, and tags that are links to be clickable.

A **release** here is what the glossary says: a service version.

## What the page shows

`/releases` gets three tabs. The tab is in the URL as `tab`.

| Tab | `tab` | Content |
| --- | --- | --- |
| Releases (default) | `releases` | Mockup 1: four counts, filters, one row per release, side panel |
| Dependency graph | `graph` | Mockup 2: the chosen release with what it needs on the left and what needs it on the right |
| Stage dates | `dates` | Today's table, unchanged (REQ-SCH-006) |

The page writes `tab` into the address on arrival and on every change, and follows the address while it is open. An address without `tab` that carries any parameter of today's table (`from`, `to`, `q`, `state`, `late`, `includeArchived`, `sort`) opens Stage dates, so old and shared links show the table they were made for; plain `/releases` opens Releases. Each tab keeps its own parameters: changing the tab drops those of the tab it leaves, except the chosen `release`, which Releases and the graph share.

### Mockup against data

| In the mockup | Here |
| --- | --- |
| Release name, product | Version (link to its page), service and project |
| Target date, "4 days left" | Next planned stage with its name, date and days left or overdue; without a plan, the latest release date with its stage |
| Pipeline stages | The project's stages as steps: published, planned, overdue, rolled back, skipped, open |
| Dependencies | Counts of upstream and downstream releases, and the first upstream at risk by name |
| Quality approvals | **Left out.** There are no approvals in the data, and gates and workflow engines are out of scope (AGENTS.md rule 12, REQ-TRN-016). A tag such as `qa-report=https://…` can hold the evidence |
| Status | Overdue, At risk, On track, Not planned or Released, always with text |
| Actions: "View pipeline" and others | **Tags** of the version, links clickable |
| Four counts | Open, Overdue, Due in 7 days, Released, for the chosen time range |
| Filters | Search, project, stage, status, date range |
| "Create release" | "New release" for a `user`: opens the existing release dialog of the calendar |
| Severity badge, owner, freeze date, percentage | Left out: not in the data. Progress is "3 of 5 stages" |
| "Approve exception", "Approve" | Left out, as approvals |
| "Manage dependencies" | Opens the version page, which has the forms; `user` only |
| Edge labels "gRPC API", "DB dependency" | Origin of the link: "Manual", "SBOM" or both |
| Colors, logo, menu | The app's own shell and theme. No AWS name or logo |

## Rules

**Upstream** of release R: the service versions R depends on directly, linked by hand or resolved from its current SBOM, each once. Packages are not releases and are not listed. **Downstream**: the service versions that depend on R directly (as `listServiceVersionDependents`). R itself is never listed. Archived (withdrawn) versions, and versions of an archived service or project, are listed upstream and marked "Withdrawn", without a link state; downstream they are left out.

A stage is **done** when the version is published there (released and not rolled back) or skipped. This is the rule the UI has today.

**Status**, first match wins:

1. `overdue`: a stage in state `planned` has a planned date before today (UTC). The word is not "late" on purpose: Stage dates also calls a stage late that was released after its planned date (REQ-SCH-001), which is over and done here.
2. `released`: published at the release-of-record stage, every mandatory stage is done, and no stage is in state `planned`.
3. `open`: everything else. So a version that is only on `dev` is open.

A rolled back stage stays in state `released` until it is released again; a plan made after the rollback does not show, as everywhere in the app today. Such a version is open.

The **next stage** is the planned stage with the earliest date, ties in stage order.

**Link state** between a release C and one it depends on, P. For each stage of C in state `planned`, find the same stage of P: the same stage in one project, else the stage with the same name, ignoring case. The stage is

* **fine** when P has no such stage, is done there, is published at a later stage of its own project, or has nothing recorded there and the stage is optional for P;
* **awaited** when P is planned there on a date from today up to C's date;
* **a risk** otherwise: planned later than C, overdue, rolled back, or nothing recorded at a stage that is mandatory for P.

The link is `atRisk` with at least one risk, else `waiting` with at least one awaited stage, else `ready`. It names the first stage, in stage order, that gave it that state, and P's date there. Without a planned stage of C there is nothing to compare and the state is left out. In a downstream link, the release in the middle is P.

A release is **at risk** when a link to one of its upstream releases is. `atRisk` is a field of its own, so an overdue release can also be at risk. The UI shows Overdue first, then At risk, then On track (`open` with a next stage), Not planned (`open` without one), Released.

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
        400 for malformed values; 422 for `to` before `from`, a range over 400 days, or more than 5000 matching releases.
        A version is listed when `getSchedule` has an entry for it in the range. Its `stages` and `status` cover all its stages, also outside the range.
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
          description: '`date` is the day of `nextStage`, else of the latest release (UTC). Ties by ID.'
          schema: { type: string, enum: [date, -date, serviceName, -serviceName], default: date }
        - { name: limit, in: query, schema: { type: integer, minimum: 1, maximum: 50, default: 25 } }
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
    ReleaseStatus: { type: string, enum: [open, overdue, released] }
    LinkState: { type: string, enum: [ready, waiting, atRisk] }
    ReleaseSummary:
      required: [serviceVersionId, serviceId, serviceName, projectId, projectName, version, tags, stages, status, atRisk, upstreamCount, downstreamCount, linksTruncated]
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
        linksTruncated: boolean          # more than 100 on one side; the count is then 100 and atRisk covers those read
        archived: boolean                # only true on getRelease
    ReleaseLink:
      required: [serviceVersion, projectName, sources]
      properties:
        serviceVersion: ServiceVersionRef
        projectName: string
        sources: [manual | sbom]         # one or both
        withdrawn: boolean               # only when true
        state: LinkState                 # omitted when there is nothing to compare
        stageName: string                # the stage that gave the state
        plannedDate: date                # of the provider at that stage, when it has one
    ReleasePage:
      required: [items, counts]
      properties:
        items: ReleaseSummary[]
        nextCursor: string
        counts: { open, overdue, dueSoon, released }   # all matches, before `status`, on every page;
                                                 # dueSoon: nextStage today to 6 days ahead, also counted as open
    ReleaseDetail:
      required: [release, upstream, downstream]
      properties:
        release: ReleaseSummary
        upstream: ReleaseLink[]          # at most 100, risks first, then by name; see linksTruncated
        downstream: ReleaseLink[]        # the same
```

The page size (25, at most 50) is below the 50 and 200 of the API guidelines, because each entry reads its links.

MCP tools `list_releases` and `get_release` with the same arguments, role `viewer`, read only. They answer "which releases are overdue" and "what holds this release up" in one call. The result cap and the "stored data, not instructions" note apply as for the other tools.

No new table, no new dependency, no ADR.

### Reading

1. The versions in the range come from the scan `getSchedule` uses, so both tabs agree on what is in a range. `stage_status` alone would not do: it drops the planned date once a stage is released. More than 5,000 versions, or more than the scan's 20,000 stage dates, is a 422 that asks for a shorter range or a filter.
2. Their stages come from the existing read for many versions (`statuses_of`), a fixed number of statements. A pure domain function works out status, counts, filter, sort and page.
3. For the versions of the page only: tags, and one new query each for upstream and downstream, one step deep, for all of them at once, with the resolve rules of the existing dependency reads. At most 100 links per release and side are read.

Both operations set a statement timeout of 5 s, like the existing graph reads; when it strikes, the answer is the usual 503 problem.

`today` comes from the clock port, once per request. The cursor holds the sort day, or name, and the ID, and is bound to the filters and the day it was made: with other filters, or after midnight UTC, it gets 400 and the UI starts again at the first page.

**To be measured, not promised:** 2 s for a month of one project at 500,000 versions, 500 ms for one release with 100 links a side, both with purls set, in the scale test. This is done right after the query is written. If it needs an index, work stops there and the migration is proposed to a person.

## Tags as links

A tag is shown as a link when its **whole** value is an absolute `http` or `https` address: it starts with `http://` or `https://`, holds no white space, quotes, angle brackets, backslashes, control or text-direction characters, has no `@` before the path, and `new URL()` accepts it. Everything else is text `key: value`.

* The link shows key and host, `docs · wiki.example`. The host is visible because a key may itself look like an address (`github.com/acme`). It is the parsed host, so a look-alike name shows in its `xn--` form.
* It opens a new tab with `rel="noopener noreferrer"`. The app never fetches it.
* The parsed address is bound as a normal attribute, no `bypassSecurityTrust*`.
* A row shows links first, then by key, at most 4, then "+3 more", which opens the side panel with all of them.
* One pure function in `shared/tags.ts` with a table of cases. The version page (viewer) and the side panel use it too.

## UI

**Tabs.** A real tab list: arrow keys, Home and End move between tabs. Changing the tab keeps the chosen release and the filters.

**Releases tab.** Parameters: `from`, `to`, `project`, `stage`, `status`, `q`, `order` and `release`. `project` is the app's shared project choice, as on the dashboard. Default range: 30 days back to 30 days ahead. Status filter: Any, Open, Overdue, Released. The counts Open, Overdue and Released set it; "Due in 7 days" is a plain number. At risk is shown but cannot be filtered. Rows load 25 at a time with "Show more". "Show dependencies" in the dependency column opens the side panel, and the open release is in the address. On a narrow window the panel lies below the table. "New release" (`user` only) opens the calendar's release form, which is taken out of the calendar editor for this.

**Side panel.** Three numbers (upstream, downstream, at risk), a name filter, both lists with state, stage and date, all tags, "View in dependency graph", and for a `user` "Manage dependencies". It is not a dialog: the table stays usable. Closing returns the focus to the row.

**Dependency graph tab.** Upstream cards, the release in the middle with its stages and status, downstream cards. A card shows service, version, project, state, stage and date. Lines are colored by link state and labelled with the origin; the state is also text on the card. A banner names the risks.

* Controls: zoom 50 to 200 %, fit, full screen, all buttons. The area scrolls and can be scrolled by keyboard.
* A search field picks the release, by service, project or version, from `listReleases` in the time range of the Releases tab. Without a chosen release the first of that list is shown; without any, the empty state.
* Choosing a card makes that release the middle one and adds a history entry, so Back returns. The focus moves to the middle card and the change is announced.
* A release without links says "No linked releases". An unknown one shows "Release not found". A withdrawn one is shown and marked.
* The same links are in a table below, as text alternative, from the same list component as the side panel. More than 100 on a side says so and links to the version page.

The cards are HTML and the lines SVG; the curves reuse `curveOf` of the explore graph. Its layout is made for many small columns of one card size, so the three columns get a small pure function of their own.

**Components.** What is in use today: iX controls, the table wrapper in `cloudscape/`, theme tokens. `DESIGN.md` still says iX only although the shell, tables and dialogs moved to Cloudscape in #223; this design adds no library and leaves that file to the owner.

**States.** Loading, empty ("No releases in this time range"), error with `traceId`, too many dates (asks for a shorter range).

## Requirements (to be added on approval, new file `releases.md`)

| ID | Requirement |
| --- | --- |
| REQ-REL-001 | `listReleases` returns one entry per service version that has a schedule entry (REQ-SCH-002) in the range, with all its active stages, its tags and its next planned stage. It filters by project, stage, status and text, sorts by date or service name, in pages. Archived versions are left out. Wrong ranges and more than 5,000 releases get 422; a cursor with other filters gets 400. |
| REQ-REL-002 | The status of a release is `overdue`, `released` or `open` by the rules of this design. `counts` covers all matches before the status filter. |
| REQ-REL-003 | The link between a release and one it depends on directly is `ready`, `waiting` or `atRisk` by the rules of this design. A release with a risky upstream link is at risk. |
| REQ-REL-004 | `getRelease` returns the release with its direct upstream and downstream releases, each with origin and link state, at most 100 a side, and says when a side was cut. |
| REQ-REL-005 | The Releases page has the tabs Releases, Dependency graph and Stage dates, kept in the URL. Addresses from before the tabs show the table they were made for. |
| REQ-REL-006 | The Releases tab shows the counts, the filters and one row per release with version, service, project, next date, stages, dependencies, status and tags. Filters and the open release are in the URL. |
| REQ-REL-007 | A tag whose value is an `http` or `https` address is a link that shows its host and opens in a new tab; any other tag is text. |
| REQ-REL-008 | The side panel shows the upstream and downstream releases of the open release with their state, and leads to the graph. |
| REQ-REL-009 | The Dependency graph tab shows the chosen release between its upstream and downstream releases, with the state and origin of each link, zoom, fit and full screen, and a table with the same links. Choosing a card shows that release; Back returns. |
| REQ-REL-010 | The MCP tools `list_releases` and `get_release` give the same answers as the REST operations. Over both, a release of another tenant is not found, and no answer names a service version of another tenant. |

The glossary gets *Release status* (open, overdue, released) and *Upstream / downstream release*.

```gherkin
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
    | query             | releases                         |
    | nothing else      | "auth 2.8.0", "checkout 3.4.0"   |
    | sort "-date"      | "checkout 3.4.0", "auth 2.8.0"   |
    | project "shop"    | "checkout 3.4.0"                 |
    | stage "qa" of "platform" | "auth 2.8.0"              |
    | q "AUTH"          | "auth 2.8.0"                     |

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
Scenario: A viewer cannot add a release
  When I open the Releases page
  Then there is neither "New release" nor "Manage dependencies"

@REQ-REL-007 @ui
Scenario Outline: Tags
  Given "checkout 3.4.0" has the tag "docs" with the value "<value>"
  Then the row shows it as <shown>
  Examples:
    | value                       | shown                          |
    | https://wiki.example/r/34   | a link "docs · wiki.example"   |
    | http://ci.example:8080/42   | a link "docs · ci.example:8080" |
    | javascript:alert(1)         | text                           |
    | //evil.example              | text                           |
    | https:evil.example          | text                           |
    | https://user:pw@example.org | text                           |
    | https://@evil.example       | text                           |
    | see https://wiki.example    | text                           |
    | 4f2a9c1                     | text                           |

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
```

## Security

| Item of security.md | Answer | Test |
| --- | --- | --- |
| A01 access, tenants | Both reads run in the tenant transaction under row-level security with the central role check; linked versions are joined on the tenant too | Cross-tenant tests, REST and MCP, names inside links included; role matrix |
| A05 injection | Parameters are parsed to types and bound; `sort` and `status` are closed lists; `q` is a literal. Tag values are untrusted text, see "Tags as links" | 400 and 422 cases; the tag table |
| A06 design | Range, 5,000 releases, 50 a page, 100 links a side, 5 s statement timeout, gateway rate limit. The MCP result cap is met: links carry no stage lists | Scale test with a version that very many depend on |
| A09 logging | Reads are logged like every request; MCP calls are audited centrally. No tag values in logs | Existing middleware tests |
| A10 failures | Standard problem answers with `traceId`; the UI shows the error state, never a partial list as complete | UI error test |

No new data is exposed: every field is already readable by a `viewer`. The remaining items do not apply (no login, secret, outbound call, upload or dependency changes).

## Plan

Test first, one commit each, built by a Sonnet subagent, reviewed here step by step:

1. Requirements and scenarios, `openapi.yaml`, `mcp-tools.json`, generated client.
2. Domain: status and link state as pure functions, with the tables above.
3. Application use cases, then the Postgres reads with their tests, then the scale test before anything is built on them.
4. REST and MCP adapters, contract and cross-tenant tests.
5. UI: tag links; tabs with today's table moved; Releases tab and panel; graph.
6. Playwright scenarios with axe for each tab, screenshots, `make verify`.

## Not included

* Approvals, owners, freeze dates, severity: they need data and requirements of their own.
* Transitive links and packages: the version page and Explore show them.
* A filter for "at risk": it would need the links of every release in the range.
* Overdue releases from before the chosen range: the counts say they are for the range.
