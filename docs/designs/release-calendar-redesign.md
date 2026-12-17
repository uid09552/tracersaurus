# Release calendar redesign ("Release Management")

* Status: Draft. Not reviewed by a Goldfish, not approved.
* Date: 2026-12-17
* Input: a mockup supplied by the owner (month calendar, release train strip, train side panel)
* Builds on: [ADR 0019](../decisions/0019-calendar-without-library.md) (own calendar, no library), [schedule.md](../requirements/schedule.md), [trains.md](../requirements/trains.md), [dashboard.md](../requirements/dashboard.md)

## 1. Problem

`/calendar` answers "what is planned or released on this day", as a plain grid. It does not show which release train an entry belongs to, how far each train is, or what a train contains. A release manager has to move between the calendar, the dashboard and the train page to get that picture.

## 2. Goals and non-goals

Goals:

* Rebuild `/calendar` to the mockup: filter bar, release train strip, richer day cells, train side panel.
* Use existing operations only: `getSchedule`, `getTimeline`, `listTrainMembers`. **No API, schema or dependency change.**
* Keep what works today: week view, URL state, the table alternative, late marking, milestones.

Non-goals:

* Editing from the calendar (drag and drop, creating entries). Dates are changed on the version page (ADR 0019).
* A new Gantt. "Timeline" links to the one on the dashboard.
* Events that are not stage dates or milestones. The mockup's "Security review" and "Go live" cards are drawn as milestones.
* Work items or external links (the link icon on "Payment-gateway 1.2.0" in the mockup).
* Changes to the app shell, side menu or header.

## 3. Layout

```
┌──────────────────────────────────────────────────────────────────────────────────┐
│ Release Management                                                               │
│ Release trains, stages and dependencies               [ Search…               ]  │
│ [Calendar] [Release trains] [Services]                                           │
│ [Month ▾ 12-2026] [Train ▾ All] [Stages ▾ ●Dev ●QA ●Prod] ☐ Show past releases   │
│                                              [Month|Week] [Timeline ↗] [Export]  │
├───────────────────────────────────────────────────────────────┬──────────────────┤
│ Release trains                                                │ RT-2026.12     ✕ │
│ ‹ RT-2026.12 In progress │ RT-2026.13 Planned │ RT-2027.01  › │ ● On track       │
│   01-12 – 19-12          │ 15-12 – 31-12      │ 05-01 – 23-01 │                  │
│   ●──●──●──○──○          │ ○──○──●──○──○      │ ○──○──○──○    │ Overview│Services│
├───────────────────────────────────────────────────────────────┤ Stages           │
│ December 2026                                  ‹  ›  [Today]  │                  │
│ Mon     Tue     Wed      Thu     Fri     Sat     Sun          │ Schedule         │
│ ┌──────┬───────┬────────┬───────┬───────┬───────┬──────┐      │  Start  01-12-26 │
│ │30    │1      │2       │3      │4      │5      │6     │      │  Target 19-12-26 │
│ │      │       │▌acme   │       │       │▌auth  │▌sket │      │                  │
│ │      │       │ 2.0.0  │       │       │ 2.1.0 │ 1.3.0│      │ Stages           │
│ │      │       │ RT-12  │       │       │ RT-12 │ RT-12│      │  ✓ Dev   done    │
│ │      │       │  [Dev] │       │       │ [Prod]│ [Dev]│      │  ◐ QA    expected│
│ ├──────┼───────┼────────┼───────┼───────┼───────┼──────┤      │  ○ Prod  open    │
│ │7     │8      │9       │10     │11     │12     │13    │      │                  │
│ │◆ feat│       │▌order  │▌cache │▌gatew │▌search│▌front│      │ Services (12)    │
│ │freeze│       │ 1.9.0  │ 1.4.1 │ 2.0.0 │ 1.4.1 │ 3.2.0│      │  ✓ acme   2.0.0  │
│ │ Late │       │  [Dev] │ [Prod]│  [QA] │ [Prod]│ [Dev]│      │  ◷ payment 4.0.0 │
│ └──────┴───────┴────────┴───────┴───────┴───────┴──────┘      │  + 8 more        │
└───────────────────────────────────────────────────────────────┴──────────────────┘
```

Below the iX medium breakpoint the side panel becomes an overlay, and below the small one the month grid is replaced by an agenda list (days with entries, in order).

## 4. Regions

### 4.1 Header and filter bar

| Mockup element | Component | Data | URL parameter |
| --- | --- | --- | --- |
| Title and subtitle | `h1.ix-text-h1` + text | static | |
| Search | `ix-input` | `getSchedule?q=` (as today) | `q` |
| Tabs | links styled as iX tabs | Calendar `/calendar`, Release trains, Services `/services` | route |
| Time range | `ix-select` of months | existing date logic | `date` |
| Release train | `ix-select` | `getTimeline` | `train` |
| Stage | `ix-select` multiple | stage names in the loaded range, filtered client-side | `stages` |
| Show past releases | `ix-checkbox` | client-side, see REQ-SCH-010 | `past` |
| Month / Week | `ix-button` group | existing | `view` |
| Timeline | link | dashboard, with the selected train | |
| Export | `ix-button` | CSV of the entries currently shown | |

The mockup has a "Dependencies" tab. There is no dependencies page (the graph lives on the dashboard, for one selected version), so the tab is left out until one exists. "Release trains" is per project today: with no project selected it opens `/projects`.

The existing State, Late and "Include withdrawn versions" filters move into a "More filters" dropdown. They are not dropped.

### 4.2 Release train strip

One card per train that overlaps a window from 30 days before to 120 days after the shown month, ordered by `startDate`, scrolled with the arrow buttons. One `getTimeline` call.

* Name, start and end date, status pill.
* The dot line is the train's milestones in date order: filled when `reached`, ring when `open`, error color and a "Late" label in the tooltip when `late`. A train without milestones shows no line.
* Clicking a card opens the side panel for that train and sets `panel=<trainId>`. It does not filter the grid; the Train filter does that.

### 4.3 Month and week grid

The existing `<table>` grid and `calendar.logic.ts`. Each entry becomes a card:

```
▌ payment-service 4.0.0      accent bar: stage color
  RT-2026.12        [QA]     train name(s); stage pill with text
```

* **Planned**: dashed accent bar. **Released**: solid accent bar and a check icon. **Late**: error icon and the word "Late". No state is told by color alone.
* **Milestone**: diamond icon, name, train name, `Reached` or `Open`.
* A month cell shows 2 cards and "+N more", which opens the week view on that day.
* A version in several trains shows the first name and "+N". A version in no train shows no train line.
* The card links to the version page.

Stage color is the index of the stage in the project's stage order modulo 4, the rule the dashboard already uses. The four colors move into shared CSS custom properties derived from iX theme tokens, used by both screens.

### 4.4 Train side panel

Opened by `panel=<trainId>`, closed by the X or Escape, focus returns to the control that opened it.

| Tab | Content | Data |
| --- | --- | --- |
| Overview | dates, status, stage list, first 4 members, "View all" | `getTimeline` + `listTrainMembers` |
| Services | all members with version and stage status | `listTrainMembers` |
| Stages | per stage: window from-to, done / expected / open | `stageWindows` + `progressOf` |

Status and stage progress reuse `trainStatus` and `progressOf` from `overview.logic.ts`, so the dashboard and the calendar cannot disagree about whether a train is delayed.

The mockup's "Timeline" tab is a link to the dashboard. Its "Dependencies" mini diagram only shows train → members, which the Services tab already says, so it is left out.

## 5. Data flow

1. In parallel: `getSchedule` for the visible range (as today, up to 5 pages) and `getTimeline` for the strip window.
2. For each train overlapping the **visible grid**: `listTrainMembers`, at most 6 requests in flight, cached by train ID for the life of the page. This builds `serviceVersionId -> train[]`, which gives the train label on cards and the Train filter.
3. The grid renders after step 1. Train labels appear when step 2 finishes.

Cost: one request per visible train, typically under 10. Above 30 visible trains, labels are loaded only for the selected train and a notice says so. If this proves slow, the follow-up is a `trains` field on `ScheduleEntry`, which is an API change with its own approval.

## 6. States

| State | Behavior |
| --- | --- |
| Loading | grid keeps its shape, `aria-busy`, skeleton in the strip |
| No entries in range | `ix-empty-state` in place of the grid, with "Clear filters" if any are set |
| No trains | strip is hidden |
| Schedule fails | error state with `traceId` |
| Timeline or members fail | entries stay; inline message with `traceId` (partial data) |
| Range cut or `truncated` | notice with a link to the table |
| `panel` names an unknown or foreign train | API 404; panel shows "Release train not found", no data |

## 7. Data model, API, tenancy

No change. Every read is an existing tenant-scoped operation with `x-roles: [viewer, user]`. The page has no write controls, so viewer and user see the same page. No tenant ID is sent.

## 8. Security

Applies from [security.md](../guardrails/security.md):

* Service, version, train and milestone names are untrusted text: Angular interpolation only, no `innerHTML`.
* CSV export: quote fields and neutralize cells starting with `=`, `+`, `-`, `@`, tab or carriage return (formula injection).
* URL parameters are untrusted: `panel` and `train` must parse as IDs before they are put in a request path; unknown values are dropped.
* Access control stays on the server. No new origin, asset or dependency.

## 9. Proposed requirements and scenarios

These change what users see and need approval before code. On approval they go to `schedule.md` and `schedule.feature`.

| ID | Requirement |
| --- | --- |
| REQ-SCH-007 | A calendar entry shows service, version, stage name, and the release trains its service version is a member of. |
| REQ-SCH-008 | The calendar shows a strip of release trains around the shown month, each with dates, status and its milestones as progress points. |
| REQ-SCH-009 | Opening a train shows a side panel with its dates, status, per-stage progress and members. Status and progress equal those on the dashboard. |
| REQ-SCH-010 | Released entries dated before today are hidden unless "Show past releases" is on. Late entries that are not released are always shown. |
| REQ-SCH-011 | Entries can be filtered by one or more stages and by one release train. Filters and the open panel are in the URL. |
| REQ-SCH-012 | Export downloads the currently shown entries as CSV, with cells that a spreadsheet would read as a formula neutralized. |

```gherkin
@REQ-SCH-007 @ui
Scenario: An entry names its release train
  Given "orders 3.4.0" is planned for "prod" on "2026-12-21" and is a member of train "RT-2026.12"
  When I open the calendar for December 2026
  Then the entry "orders 3.4.0" on 21 December shows stage "prod" and train "RT-2026.12"

@REQ-SCH-008 @ui
Scenario: The strip shows milestone progress
  Given train "RT-2026.12" runs from "2026-12-01" to "2026-12-19"
  And it has 2 reached milestones and 1 open milestone
  When I open the calendar for December 2026
  Then the card "RT-2026.12" shows 2 filled points and 1 open point

@REQ-SCH-009 @ui
Scenario: The panel shows a delayed train as delayed
  Given today is "2026-12-17"
  And a member of train "RT-2026.12" is planned for "qa" on "2026-12-10" and not released
  When I open the panel of "RT-2026.12"
  Then its status is "Delayed"

@REQ-SCH-009 @ui
Scenario: A foreign train is not shown
  Given train "X" belongs to another tenant
  When I open the calendar with the panel parameter set to the ID of "X"
  Then the panel shows "Release train not found"

@REQ-SCH-010 @ui
Scenario: Past releases are hidden by default
  Given today is "2026-12-17"
  And "orders 3.4.0" was released to "prod" on "2026-12-05"
  And "cart 2.0.0" is planned for "prod" on "2026-12-10" and not released
  When I open the calendar for December 2026
  Then I do not see "orders 3.4.0"
  And I see "cart 2.0.0" marked late
  When I turn on "Show past releases"
  Then I see "orders 3.4.0" on 5 December

@REQ-SCH-011 @ui
Scenario: Filtering by stage and train
  Given train "RT-2026.12" has "orders 3.4.0" planned for "qa" and "prod" in December 2026
  And "cart 2.0.0", in no train, is planned for "qa" in December 2026
  When I filter by stage "qa" and train "RT-2026.12"
  Then I see exactly the entry "orders 3.4.0" / "qa"
  And reloading the page shows the same entries

@REQ-SCH-012 @ui
Scenario: Export neutralizes formulas
  Given a service named "=cmd" has a shown entry
  When I export the calendar
  Then the CSV cell for the service is "'=cmd"
```

## 10. Alternatives considered

* **FullCalendar or another calendar library.** Rejected: ADR 0019 decided this, and nothing in the mockup needs more than a table of days.
* **Add `trains` to `ScheduleEntry` now.** One request instead of N, but it is an API, backend and MCP change for a display label. Deferred until the client-side join is measured as too slow.
* **A new page next to `/calendar`.** Rejected: two calendars over the same data.
* **Copy the mockup's colors and date format.** Rejected: DESIGN.md requires theme tokens and DD-MM-YYYY dates.

## 11. Verification

* Unit tests first, in `calendar.logic.spec.ts`: member join, stage and train filter, past-release filter, strip window, CSV escaping, URL parameter parsing.
* Playwright: the scenarios above, the existing calendar tests, axe on the page with the panel open and closed, one compact-width run.
* Golden dataset: unchanged. No API answer changes.
* `make verify`.

## 12. Tasks, after approval

Each starts with its failing test and is one pull request.

1. Shared stage color tokens; dashboard switches to them (no visible change intended).
2. Entry cards with stage pill and train label (007).
3. Filter bar: stages, train, past releases, "More filters" (010, 011).
4. Release train strip (008).
5. Side panel (009).
6. CSV export (012).
7. Compact-width agenda list and axe pass.

## 13. Open points

* The dashboard's stage colors are hard-coded hex today, against DESIGN.md. Task 1 fixes this for the four stage colors only; the other hex values there are out of scope.
* Stages are per project. In the tenant-wide calendar, the stage filter matches by name, and the same name can get different colors in two projects with different stage orders. The pill always carries the name.
