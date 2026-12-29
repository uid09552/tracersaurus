# Review: releases overview and dependency graph

Three fresh-context reviewers read the first draft of [releases-overview.md](releases-overview.md) on 2026-12-28: codebase, implementation readiness, security and scope. A review is evidence for a person's decision, not an approval.

## Blockers

| Finding | Change |
| --- | --- |
| `released` was wrong for optional stages: a version only on `dev` counted as Released | The release-of-record stage must be published; scenario without mandatory stages |
| `stage_status` cannot answer the range or show a rollback | Versions come from the scan of `getSchedule`, stages from the existing read for many versions |
| "Due in 7 days" was a status filter that does not exist | It is a plain number; filter options are listed |
| Tab addresses contradicted each other; old links with only a range opened the new tab | `tab` is always written; any parameter of the old table opens Stage dates |

## Major

| Finding | Change |
| --- | --- |
| Link state gave false risks (optional stage, already in `prod`, withdrawn) | Each case decided, with scenarios |
| Which stage a link names was contradictory; `nextStage` was ambiguous | Defined, with a scenario |
| "Late" had two meanings on one page | The release status is called Overdue |
| Status, links and counts were not bounded; no statement timeout | 5,000 releases, 50 a page, 100 links a side, 5 s timeout |
| The time limits had no evidence, and an index may be missing | Measured before anything is built on the query; a migration would be proposed separately |
| `get_release` could exceed the MCP result limit | Links no longer carry stage lists |
| `new URL()` accepts malformed addresses; a key can look like a host | Strict form first; the host is visible |
| Paging, graph states, focus and Back were open | Specified |
| Filters, paging, limits and MCP had no scenario; `qa` was mandatory and skipped | Scenarios added and corrected; REQ-REL-010 |
| Security answers were incomplete | Table per item |

## Accepted as they are

* Zoom, fit and full screen could be left out of a first version. Kept: the owner's mockup shows them.
* Overdue releases from before the time range are not listed. The counts say they are for the range.
* A plan made after a rollback does not show, as everywhere in the app today.
* The `project` parameter also changes the project the dashboard opens with, as on other pages.
