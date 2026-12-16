# ADR 0019: The release calendar without a calendar library

* Status: Accepted
* Date: 2026-12-16
* Approver: max rgbg, by merging the pull request that brings this record (the standing instruction of the session is that approval happens in the pull request). It was written together with the first implementation, which is a deviation from "ADR first"; the options below were weighed before the code and are not a justification after the fact.

## Context

Task T5.2 asks for a release calendar with a week view and a month view, filters in the URL and a table alternative, and says that "the library is chosen by ADR, wrapped, themed with tokens". Task T5.5 asks for a Gantt-like timeline and says the library for calendar and Gantt is decided in T5.2.

What exists: the dashboard already draws the Gantt-like view (train bars, stage windows, milestone markers, today line) with its own table markup and the iX theme tokens (`release-grid`, `train-timeline`; REQ-DSH-021, 034 to 040), and the table view of the schedule (T5.3, `/releases`) is the accessible alternative. The data comes from `getSchedule`, which already takes a range of at most 400 days and returns one entry per service version and stage.

[DESIGN.md](../../DESIGN.md) and AGENTS.md rule 4 allow Siemens iX only. iX has date pickers but no calendar grid or scheduler.

## Options

* **A. FullCalendar.** Complete: drag and drop, resource views, recurrence. Its Angular wrapper and the plugins add several packages and a large bundle (the frontend initial bundle budget is already exceeded), it brings its own CSS that must be themed to the iX tokens, and almost all of it is unused: entries are read-only, one per day and stage, with no times of day.
* **B. A lighter calendar library (for example `angular-calendar`).** Smaller, but it depends on `date-fns` and on Angular version support that has lagged behind new Angular releases, and still needs theming.
* **C. Own components over the existing data (chosen).** A month grid and a week grid are a table of days. The date arithmetic is a small pure module with unit tests; the cells are plain table markup with theme tokens, like the release grid on the dashboard. No dependency, no extra bundle, and the grid is a real `<table>`, which is the better base for keyboard and screen reader use than a canvas or absolutely positioned boxes.

## Decision

Option C. The release calendar is an own page (`/calendar`, `ScheduleCalendar`) with a pure logic module (`calendar.logic.ts`). It reads `getSchedule` for the visible range (the whole weeks that cover the month, or one week), follows the cursor up to five pages of 200 entries, and says so when the range is cut. View, day and filters live in the URL. The table view is the text alternative and receives the same range and filters.

The Gantt-like timeline stays what it is on the dashboard; no library is introduced for it either. If a later requirement needs drag and drop, time of day or resources, this ADR is superseded by one that chooses between A and B with the then-current versions.

## Consequences

* No new dependency, no licence or advisory review, no change to `package.json`.
* The date rules (weeks start on Monday, UTC days, month-end clipping) are tested in `calendar.logic.spec.ts`, so they do not depend on the browser's time zone.
* Month cells show three entries and count the rest; the full day is one click away in the week view. Entries cannot be moved in the calendar; dates are changed on the version page.
* Milestones of release trains are not `getSchedule` entries. The calendar reads them from `getTimeline` for the same range and draws them in their day cells (T5.5); if that call fails, the entries stay and the failure is shown.
